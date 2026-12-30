"""Keyboard interactions shared by Playwright and native W3C input dispatch."""

from ui_records import value


class Keyboard:
    def __init__(self, page):
        self.page = page

    def focus(self, selector):
        element = self.page.visible(selector)
        self.page.evaluate(
            "arguments[0].focus(); arguments[0].scrollIntoView({block:'center'});", [element]
        )
        assert self.page.evaluate("return document.activeElement===arguments[0]", [element])
        return element

    def activate(self, selector):
        element = self.focus(selector)
        checkbox = self.page.evaluate(
            "return arguments[0].type==='checkbox' || arguments[0].type==='radio'", [element]
        )
        self.page.key(" " if checkbox else "\ue007")

    def enter(self, selector, text):
        element = self.focus(selector)
        self.page.transport.chord("\ue009", "a")
        self.page.transport.type_text(element, text)
        self.page.actions.append({"action": "keyboard-input", "selector": selector})
        assert value(self.page, selector) == text

    def select(self, selector, desired):
        def loaded():
            element = self.page.visible(selector)
            options = self.page.evaluate(
                "return [...arguments[0].options].map(o=>o.value)", [element]
            )
            return options if desired in options and not self.page.disabled(selector) else None

        options = self.page.wait(loaded, "Keyboard selection options did not load")
        self.focus(selector)
        self.page.key("\ue011")
        for _ in range(options.index(desired)):
            self.page.key("\ue015")
        self.page.key("\ue007")
        self.page.wait(
            lambda: value(self.page, selector) == desired,
            "Native keyboard selection did not choose the requested value",
        )
