"""Synthetic native records for impact checks, created by sole-active Java before measurement."""

import json
import uuid
from pathlib import Path

from native_fixture import write_json
from native_oracle import NativeOracle, dto, type_id


def prepare(fixture):
    reference = fixture.reference
    package = next(
        Path(p) for p in fixture.settings["catalogs"] if (Path(p) / "quality.json").is_file()
    )
    bundle = json.loads((package / "quality.json").read_text())
    definitions = bundle["definitions"]
    namespace = "OM_GOV_" + uuid.uuid4().hex[:12].upper()
    oracle = NativeOracle(reference, {"namespace": namespace}, client_directory="client")
    oracle.token = reference.login()
    try:
        if not reference.rows(
            "openbis_prod", "SELECT code FROM controlled_vocabularies WHERE code='QUALITY_STAGES'"
        ):
            oracle.create(
                "createVocabularies",
                [
                    dto(
                        "vocabulary.create.VocabularyCreation",
                        code="QUALITY_STAGES",
                        description=definitions["vocabularies"][0]["description"]["default"],
                        terms=[
                            dto(
                                "vocabulary.create.VocabularyTermCreation",
                                code=t["code"],
                                label=t["label"]["default"],
                                description=t["description"]["default"],
                                ordinal=t["ordinal"],
                                official=t["official"],
                            )
                            for t in definitions["vocabularyTerms"]
                        ],
                    )
                ],
            )
        for prop in definitions["propertyDefinitions"]:
            code = prop["ref"]["code"]
            assert code in ("QUALITY_SCORE", "QUALITY_STAGE")
            if not reference.rows(
                "openbis_prod", f"SELECT code FROM property_types WHERE code='{code}'"
            ):
                extra = (
                    {"vocabularyId": dto("vocabulary.id.VocabularyPermId", permId="QUALITY_STAGES")}
                    if prop["vocabulary"]
                    else {}
                )
                oracle.create(
                    "createPropertyTypes",
                    [
                        dto(
                            "property.create.PropertyTypeCreation",
                            code=code,
                            label=prop["label"]["default"],
                            description=prop["description"]["default"],
                            dataType=prop["dataType"],
                            **extra,
                        )
                    ],
                )
        if not reference.rows(
            "openbis_prod", "SELECT code FROM sample_types WHERE code='QUALITY_SPECIMEN'"
        ):
            oracle.create(
                "createSampleTypes",
                [
                    dto(
                        "sample.create.SampleTypeCreation",
                        code="QUALITY_SPECIMEN",
                        description=definitions["entityTypes"][0]["description"]["default"],
                        generatedCodePrefix="QC",
                        propertyAssignments=[
                            dto(
                                "property.create.PropertyAssignmentCreation",
                                propertyTypeId=dto(
                                    "property.id.PropertyTypePermId", permId=a["property"]["code"]
                                ),
                                mandatory=a["required"],
                                ordinal=a["ordinal"],
                                section=a["section"]["default"],
                                showInEditView=a["visibleInEdit"],
                            )
                            for a in definitions["propertyAssignments"]
                        ],
                    )
                ],
            )
        space = reference.rows("openbis_prod", "SELECT code FROM spaces ORDER BY id LIMIT 1")[0][
            "code"
        ]
        samples = []
        for suffix, properties in (
            ("TERM", {"QUALITY_SCORE": "5", "QUALITY_STAGE": "RECEIVED"}),
            ("MISSING", {"QUALITY_SCORE": "7"}),
        ):
            samples.append(
                dto(
                    "sample.create.SampleCreation",
                    code=namespace + "_" + suffix,
                    typeId=type_id("QUALITY_SPECIMEN"),
                    spaceId=dto("space.id.SpacePermId", permId=space),
                    properties=properties,
                )
            )
        ids = oracle.create("createSamples", samples)
        write_json(
            fixture.root / "native-impact-seed.json",
            {
                "fixture_only": True,
                "origin": "native-java-api",
                "phase": "before-preservation-window",
                "namespace": namespace,
                "sample_ids": ids,
                "purpose": "In-use vocabulary, datatype and newly-required-value impact rejection",
            },
        )
    finally:
        reference.rpc("logout", [oracle.token])
