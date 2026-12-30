"""One action vocabulary and DOM assertions for browser and native workflow cases."""

import time

FIND = r"""
const query = arguments[0];
const visible = e => !!e && e.getClientRects().length > 0 &&
  getComputedStyle(e).visibility !== 'hidden';
const text = s => (s || '').replace(/\s+/g, ' ').trim();
const name = e => text(e.getAttribute('aria-label') ||
  (e.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean)
    .map(id => document.getElementById(id)?.textContent || '').join(' ') || e.textContent);
const matches = value => query.exact === false ? text(value).includes(query.name) : text(value) === query.name;
let candidates;
if (query.css) candidates = [...document.querySelectorAll(query.css)];
else if (query.label) candidates = [...new Set([
  ...[...document.querySelectorAll('label')]
    .filter(e => text(e.textContent) === query.label).map(e => e.control),
  ...[...document.querySelectorAll('[aria-label],[aria-labelledby]')]
    .filter(e => name(e) === query.label)
])];
else if (query.role) {
  const native = {button:'button,input[type=submit]',link:'a[href]',heading:'h1,h2,h3,h4,h5,h6',
    textbox:'input:not([type]),input[type=text],input[type=url],input[type=search],textarea',
    checkbox:'input[type=checkbox]',combobox:'select',region:'section[aria-label]'};
  const selector = (native[query.role] || '') + (native[query.role] ? ',' : '') + '[role="'+query.role+'"]';
  candidates = [...document.querySelectorAll(selector)].filter(e => matches(name(e)));
} else if (query.text) candidates = [...document.querySelectorAll('body *')]
  .filter(e => text(e.textContent) === query.text &&
    ![...e.children].some(child => text(child.textContent) === query.text));
else throw new Error('Unsupported scenario selector');
candidates = candidates.filter(visible);
if (query.index !== undefined) return candidates[query.index] || null;
if (candidates.length > 1) throw new Error('Scenario selector is ambiguous');
return candidates[0] || null;
"""


class BrowserTransport:
    def __init__(self, page):
        self.page = page

    @staticmethod
    def function(script):
        return "args => (function(){" + script + "}).apply(null,args)"

    def evaluate(self, script, arguments=()):
        return self.page.evaluate(self.function(script), list(arguments))

    def find(self, script, arguments):
        handle = self.page.evaluate_handle(self.function(script), list(arguments))
        element = handle.as_element()
        if element is None:
            handle.dispose()
        return element

    def navigate(self, uri):
        self.page.goto(uri)

    def click(self, element):
        element.click()

    def fill(self, element, text):
        element.fill(text)

    def key(self, value):
        self.page.keyboard.press(
            {
                "\ue004": "Tab",
                "\ue007": "Enter",
                "\ue00c": "Escape",
                "\ue011": "Home",
                "\ue015": "ArrowDown",
                " ": "Space",
            }.get(value, value)
        )

    def chord(self, modifier, key):
        self.page.keyboard.press({"\ue009": "Control"}[modifier] + "+" + key)

    def type_text(self, element, text):
        self.page.keyboard.insert_text(text)

    def screenshot(self, path):
        self.page.screenshot(path=str(path), full_page=True)

    def pause(self, seconds):
        # Pump Playwright's callbacks while real service requests are in flight.
        self.page.wait_for_timeout(seconds * 1000)


class NativeTransport:
    def __init__(self, driver):
        self.driver = driver

    def __getattr__(self, name):
        return getattr(self.driver, name)

    def find(self, script, arguments):
        return self.driver.evaluate(script, arguments)

    def pause(self, seconds):
        time.sleep(seconds)


class Page:
    def __init__(self, transport, origin, *, timeout=120):
        self.transport, self.origin, self.timeout = transport, origin.rstrip("/"), timeout
        self.actions = []
        self.errors, self.external = [], []
        self.monitor()

    def monitor(self):
        self.evaluate("""
if (!window.openmisAcceptanceErrors) {
  window.openmisAcceptanceErrors=[];
  addEventListener('error',()=>window.openmisAcceptanceErrors.push('pageerror'));
  addEventListener('unhandledrejection',()=>window.openmisAcceptanceErrors.push('unhandledrejection'));
}
""")

    def collect_diagnostics(self):
        observed = self.evaluate(
            """
const errors = window.openmisAcceptanceErrors || [];
window.openmisAcceptanceErrors = [];
const resources = performance.getEntriesByType('resource').map(e => e.name)
  .filter(uri => !uri.startsWith(arguments[0]+'/') && !uri.startsWith('ipc:') &&
    !uri.startsWith('http://ipc.localhost/') && !uri.startsWith('data:'));
return {errors, resources};
""",
            [self.origin],
        )
        self.errors.extend(observed["errors"])
        self.external.extend(observed["resources"])

    def evaluate(self, script, arguments=()):
        return self.transport.evaluate(script, arguments)

    def find(self, selector):
        return self.transport.find(FIND, [selector])

    def wait(self, check, message):
        deadline = time.monotonic() + self.timeout
        while True:
            result = check()
            if result:
                return result
            if time.monotonic() >= deadline:
                raise AssertionError(message)
            self.transport.pause(0.05)

    def visible(self, selector):
        return self.wait(
            lambda: self.find(selector),
            "Expected graphical control did not appear: " + str(selector),
        )

    def absent(self, selector):
        self.wait(
            lambda: self.find(selector) is None, "Unexpected graphical content remains visible"
        )

    def goto(self, route):
        if not route.startswith("/") or route.startswith("//"):
            raise ValueError("Scenario navigation must remain on the configured application origin")
        self.collect_diagnostics()
        self.transport.navigate(self.origin + route)
        self.monitor()
        self.actions.append({"action": "navigate", "route": route})

    def click(self, selector):
        self.transport.click(self.visible(selector))
        self.actions.append({"action": "click", "selector": selector})

    def fill(self, selector, text):
        self.transport.fill(self.visible(selector), text)
        # A session or password form may use this same interface: omit values.
        self.actions.append({"action": "fill", "selector": selector})

    def select(self, selector, *, value=None, label=None, index=None):
        if sum(v is not None for v in [value, label, index]) != 1:
            raise ValueError("Choose exactly one option selector")

        def choose():
            control = self.find(selector)
            if control is None:
                return False
            return self.evaluate(
                """
const [control, choice] = arguments;
if (control.tagName !== 'SELECT') throw new Error('Not a selection control');
if (control.matches(':disabled')) return false;
const options = [...control.options];
const found = options.find((option, i) => choice.value !== null ? option.value === choice.value :
  choice.label !== null ? option.label === choice.label : i === choice.index);
if (!found || found.disabled) return false;
control.value = found.value;
control.dispatchEvent(new Event('input',{bubbles:true}));
control.dispatchEvent(new Event('change',{bubbles:true}));
return true;
""",
                [control, {"value": value, "label": label, "index": index}],
            )

        self.wait(choose, "Enabled selection option did not become available: " + str(selector))
        self.actions.append({"action": "select", "selector": selector})

    def checked(self, selector):
        return self.evaluate("return arguments[0].checked", [self.visible(selector)])

    def disabled(self, selector):
        return self.evaluate("return arguments[0].matches(':disabled')", [self.visible(selector)])

    def text(self, selector):
        return self.evaluate("return arguments[0].textContent", [self.visible(selector)])

    def contains(self, selector, text):
        self.wait(
            lambda: text in self.text(selector),
            "Expected graphical text did not appear in " + str(selector),
        )

    def key(self, value):
        self.transport.key(value)
        self.actions.append({"action": "key", "key": value})

    def screenshot(self, path):
        self.transport.screenshot(path)

    @property
    def url(self):
        return self.evaluate("return location.href")
