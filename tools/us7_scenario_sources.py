"""Account for receipt-delivery waits without weakening frozen workflow assertions."""

import ast

from native_fixture import digest

WAITS = {
    "pending": "The page did not receive a new operation receipt before its independent readback",
    "settle": "The page did not receive the accepted operation receipt before dispatch",
}


def receipt_waits(tree):
    found = {}
    for node in tree.body:
        if not isinstance(node, ast.FunctionDef) or node.name not in WAITS:
            continue
        for statement in node.body:
            if not isinstance(statement, ast.Expr) or not isinstance(statement.value, ast.Call):
                continue
            call = statement.value
            if (
                isinstance(call.func, ast.Attribute)
                and isinstance(call.func.value, ast.Name)
                and call.func.value.id == "page"
                and call.func.attr == "wait"
                and len(call.args) == 2
                and isinstance(call.args[1], ast.Constant)
                and call.args[1].value == WAITS[node.name]
            ):
                assert node.name not in found
                found[node.name] = ast.dump(statement)
    return found


def without_waits(tree, allowed):
    for node in tree.body:
        if isinstance(node, ast.FunctionDef) and node.name in allowed:
            node.body = [s for s in node.body if ast.dump(s) != allowed[node.name]]
    return ast.dump(tree)


def sources(root, variants):
    assert 1 <= len(variants) <= 3
    current_path = root / "tools/ui_actions.py"
    current = ast.parse(current_path.read_text())
    allowed = receipt_waits(current)
    assert set(allowed) == set(WAITS)
    baseline = without_waits(current, allowed)
    first = next(iter(variants.values()))
    for value in variants.values():
        assert first["files"].keys() == value["files"].keys()
        assert all(
            name == "ui_actions.py" or sha == value["files"][name]
            for name, sha in first["files"].items()
        )
        path = value["root"] / "ui_actions.py"
        assert digest(path) == value["files"]["ui_actions.py"]
        assert without_waits(ast.parse(path.read_text()), allowed) == baseline, (
            "Existing workflow steps and assertions must be unchanged"
        )
    return {
        "comparison": (
            "The sole permitted source delta adds the current page.wait calls before "
            "synchronous operation-list reads and native dispatch. They deliver accepted "
            "receipts to the DOM before blocking Playwright's response callbacks. AST "
            "comparison confirms every existing workflow step and assertion remains "
            "unchanged. Desktop uses an independent WebDriver/relay transport. All "
            "matrix variants use identical application artifacts; the separate browser "
            "regression must also pass with the current helper."
        ),
        "current_helper_sha256": digest(current_path),
        "variants": {sha: value["files"] for sha, value in variants.items()},
    }
