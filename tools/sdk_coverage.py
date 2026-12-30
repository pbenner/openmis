"""Derive SDK coverage from observed calls; absent cases remain explicit failures."""


def operations(catalog):
    return {
        op["operationId"]: op
        for methods in catalog["paths"].values()
        for op in methods.values()
        if isinstance(op, dict) and "operationId" in op
    }


def coverage(client, catalog):
    result = {}
    for name, operation in operations(catalog).items():
        calls = [
            (index, value) for index, value in enumerate(client.calls) if value["operation"] == name
        ]
        success = [(index, value) for index, value in calls if value["outcome"] == "success"]
        negative = [(index, value) for index, value in calls if value["outcome"] == "problem"]
        observed = {str(value["status"]) for _, value in success}
        missing = [
            code
            for code in operation["responses"]
            if (code.startswith("2") and code not in observed)
            or (code == "default" and not negative)
        ]
        result[name] = {
            "success": {"passed": bool(success), "calls": [index for index, _ in success]},
            "negative_responses": [
                {
                    "passed": value["status"] >= 400,
                    "status": value["status"],
                    "call": index,
                    "typed_problem_preserved": value["typed_problem_preserved"] is True,
                }
                for index, value in negative
            ],
            "uncovered_declared_responses": missing,
        }
    return result


def require_complete(result):
    missing = {
        name: value["uncovered_declared_responses"]
        for name, value in result.items()
        if not value["success"]["passed"]
        or value["uncovered_declared_responses"]
        or any(not item["typed_problem_preserved"] for item in value["negative_responses"])
    }
    if len(result) != 96 or missing:
        raise ValueError("Native SDK operation coverage is incomplete: " + repr(missing))
