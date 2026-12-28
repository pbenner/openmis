"""Additional isolated native movement observations; invoked by the main probe."""

from native_oracle import dto, type_id


def field(value):
    return dto("common.update.FieldUpdateValue", isModified=True, value=value)


def run(probe):
    def create(kind, plural, cls, **fields):
        result = probe.request("create" + plural, [dto(f"{kind}.create.{cls}Creation", **fields)])
        if not isinstance(result, list) or len(result) != 1 or "permId" not in result[0]:
            raise RuntimeError("Unexpected native destination identity")
        probe.destinations[kind] = result[0]
        probe.report["destination_ids"] = probe.destinations
        probe.save()
        return result[0]

    destination_space = create(
        "space", "Spaces", "Space", code=probe.ids["space"]["permId"] + "_DEST"
    )
    destination_project = create(
        "project", "Projects", "Project", code="DESTINATION", spaceId=destination_space
    )
    destination_collection = create(
        "experiment",
        "Experiments",
        "Experiment",
        code="DESTINATION",
        projectId=destination_project,
        typeId=type_id(probe.seed["namespace"] + "_COLLECTION", "EXPERIMENT"),
    )
    probe.capture("movement_before")

    def update(label, kind, **fields):
        # A rejected request is an observation too. Its state is captured, then
        # the next request supplies a complete placement rather than relying on
        # a previous request having succeeded.
        try:
            probe.update(kind, **fields)
        except RuntimeError as error:
            result = {"accepted": False, "error": probe.reference.sanitize(str(error))[:2000]}
        else:
            result = {"accepted": True}
        probe.report.setdefault("movement_results", {})[label] = result
        probe.capture(label)

    for label, space, project, collection in [
        (
            "object_to_destination_collection",
            destination_space,
            destination_project,
            destination_collection,
        ),
        ("object_to_destination_space", destination_space, None, None),
        ("object_to_shared", None, None, None),
        ("object_to_original_project", probe.ids["space"], probe.ids["project"], None),
        (
            "object_to_original_collection",
            probe.ids["space"],
            probe.ids["project"],
            probe.ids["experiment"],
        ),
        (
            "object_same_collection",
            probe.ids["space"],
            probe.ids["project"],
            probe.ids["experiment"],
        ),
    ]:
        update(
            label,
            "sample",
            spaceId=field(space),
            projectId=field(project),
            experimentId=field(collection),
        )
    update(
        "dataset_to_collection",
        "dataset",
        sampleId=field(None),
        experimentId=field(destination_collection),
    )
    update(
        "dataset_to_original_object",
        "dataset",
        sampleId=field(probe.ids["sample"]),
        experimentId=field(probe.ids["experiment"]),
    )
    update("collection_to_destination_project", "experiment", projectId=field(destination_project))
    update("collection_to_original_project", "experiment", projectId=field(probe.ids["project"]))
    update("collection_same_project", "experiment", projectId=field(probe.ids["project"]))
    for label, container, cross_scope in [
        ("component_created", probe.ids["sample"], False),
        ("nested_component", None, False),
        ("cross_scope_component", probe.ids["sample"], True),
    ]:
        if container is None:
            if not probe.components:
                break
            container = probe.components[0]
        try:
            result = probe.request(
                "createSamples",
                [
                    dto(
                        "sample.create.SampleCreation",
                        code=label.lower(),
                        typeId=type_id(probe.seed["namespace"] + "_REFERENCE"),
                        spaceId=destination_space if cross_scope else probe.ids["space"],
                        projectId=destination_project if cross_scope else probe.ids["project"],
                        experimentId=destination_collection
                        if cross_scope
                        else probe.ids["experiment"],
                        containerId=container,
                    )
                ],
            )
        except RuntimeError as error:
            observation = {"accepted": False, "error": probe.reference.sanitize(str(error))[:2000]}
        else:
            if not isinstance(result, list) or len(result) != 1 or "permId" not in result[0]:
                raise RuntimeError("Unexpected native component identity")
            probe.components.append(result[0])
            probe.report["component_ids"] = probe.components
            probe.save()
            observation = {"accepted": True}
        probe.report.setdefault("component_results", {})[label] = observation
        probe.capture(label)
    for label, space, project, collection in [
        (
            "container_object_to_destination",
            destination_space,
            destination_project,
            destination_collection,
        ),
        (
            "container_object_restored",
            probe.ids["space"],
            probe.ids["project"],
            probe.ids["experiment"],
        ),
    ]:
        update(
            label,
            "sample",
            spaceId=field(space),
            projectId=field(project),
            experimentId=field(collection),
        )
    update(
        "collection_with_components_to_destination",
        "experiment",
        projectId=field(destination_project),
    )
    update(
        "collection_with_components_restored", "experiment", projectId=field(probe.ids["project"])
    )
    update("project_to_destination_space", "project", spaceId=field(destination_space))
    update("project_to_original_space", "project", spaceId=field(probe.ids["space"]))
    update("project_same_space", "project", spaceId=field(probe.ids["space"]))
    for label, space in [("reference_to_shared", None), ("reference_restored", probe.ids["space"])]:
        try:
            probe.request(
                "updateSamples",
                [
                    dto(
                        "sample.update.SampleUpdate",
                        sampleId=probe.references[0],
                        spaceId=field(space),
                        projectId=field(None),
                        experimentId=field(None),
                    )
                ],
            )
        except RuntimeError as error:
            observation = {"accepted": False, "error": probe.reference.sanitize(str(error))[:2000]}
        else:
            observation = {"accepted": True}
        probe.report.setdefault("movement_results", {})[label] = observation
        probe.capture(label)
