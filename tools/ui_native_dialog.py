"""Operate only an owned application's actual GTK chooser through AT-SPI."""

import argparse
import json
import time
from pathlib import Path


def run(pid, title, path):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    def wait(check, message):
        deadline = time.monotonic() + 40
        while time.monotonic() < deadline:
            while GLib.MainContext.default().pending():
                GLib.MainContext.default().iteration(False)
            result = check()
            if result:
                return result
            time.sleep(0.05)
        raise RuntimeError(message)

    def children(node):
        count = node.get_child_count()
        if count < 0:  # Defunct accessibility nodes after a chooser is destroyed.
            return []
        if count > 4096:
            raise RuntimeError("Native dialog accessibility tree exceeds its budget")
        return [node.get_child_at_index(i) for i in range(count)]

    def dialog():
        desktop = Atspi.get_desktop(0)
        if desktop is None:
            return None
        for app in children(desktop):
            if app.get_process_id() == pid:
                for window in children(app):
                    if window.get_name() == title and window.get_role_name() in {
                        "file chooser",
                        "dialog",
                    }:
                        return window
        return None

    chosen = wait(dialog, "The owned application did not open its native chooser")

    def controls():
        queue, found = [chosen], []
        while queue:
            node = queue.pop(0)
            if node is None or not node.get_state_set().contains(Atspi.StateType.SHOWING):
                continue
            found.append(node)
            if len(found) > 512:
                raise RuntimeError("Native dialog control inventory exceeds its budget")
            # File-list contents are irrelevant to choosing an explicit path and
            # can disclose unrelated filenames. Never traverse that inventory.
            if node.get_role_name() not in {"table", "table cell", "tree"}:
                queue.extend(children(node))
        return found

    def action(node, name):
        interface = node.get_action_iface()
        if interface:
            for index in range(interface.get_n_actions()):
                if interface.get_action_name(index) == name:
                    return interface.do_action(index)
        return False

    if path is not None:
        if not path.is_absolute():
            raise ValueError("An explicit absolute fixture path is required")
        if title != "Save verified download":
            assert any(action(node, "show_location") for node in controls()), (
                "No native location action"
            )

        def editor():
            found = [
                node
                for node in controls()
                if node.get_editable_text_iface()
                and node.get_state_set().contains(Atspi.StateType.EDITABLE)
            ]
            if len(found) > 1:
                raise RuntimeError("Native location editor is ambiguous")
            return found[0] if found else None

        entry = wait(editor, "The native chooser did not expose its location editor")
        if not entry.get_component_iface().grab_focus():
            raise RuntimeError("The native location editor could not receive focus")
        assert entry.get_editable_text_iface().set_text_contents(str(path))
    label = "Cancel" if path is None else "Select"

    def button():
        buttons = [
            node
            for node in controls()
            if node.get_role_name() == "push button" and node.get_name() == label
        ]
        if len(buttons) > 1:
            raise RuntimeError("Native chooser action is ambiguous")
        if len(buttons) == 1:
            state = buttons[0].get_state_set()
            if state.contains(Atspi.StateType.SENSITIVE) and state.contains(
                Atspi.StateType.ENABLED
            ):
                return buttons[0]
        return None

    target = wait(button, "The native chooser action did not become available")
    if not action(target, "click"):
        raise RuntimeError("The native chooser action could not be activated")
    wait(lambda: dialog() is None, "The native chooser did not accept the requested action")
    return {
        "dialog": title,
        "action": "cancel" if path is None else "select",
        "transport": "AT-SPI native controls",
        "application_pid": pid,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument(
        "--title",
        choices=["Save verified download", "Select files", "Select directory"],
        required=True,
    )
    parser.add_argument("--path", type=Path)
    args = parser.parse_args()
    print(json.dumps(run(args.pid, args.title, args.path)))
