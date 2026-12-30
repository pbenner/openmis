"""Observe synthetic metadata lifecycle through the sole active native writer.

No OpenMIS SQL mutations or predicted defaults participate in these observations.
Only definitions in a newly generated namespace are created, updated or removed.
"""

import argparse
import json
import uuid
from pathlib import Path

from compatibility_fixture import CycleFixture
from compatibility_reference import verify_installed_reference
from native_fixture import digest, load_config, write_json
from native_oracle import NativeOracle, dto, type_id


def field(value):
    return dto("common.update.FieldUpdateValue", isModified=True, value=value)


def snapshot(reference, prefix):
    result = {}
    for table in ("sample_types", "experiment_types", "data_set_types", "property_types"):
        result[table] = reference.rows(
            "openbis_prod", f"SELECT * FROM {table} WHERE code LIKE '{prefix}%' ORDER BY id"
        )
    result["controlled_vocabularies"] = reference.rows(
        "openbis_prod", f"SELECT * FROM controlled_vocabularies WHERE code='{prefix}' ORDER BY id"
    )
    result["controlled_vocabulary_terms"] = reference.rows(
        "openbis_prod",
        f"SELECT t.* FROM controlled_vocabulary_terms t JOIN controlled_vocabularies v ON v.id=t.covo_id WHERE v.code='{prefix}' ORDER BY t.id",
    )
    for table, types, key in (
        ("sample_type_property_types", "sample_types", "saty_id"),
        ("experiment_type_property_types", "experiment_types", "exty_id"),
        ("data_set_type_property_types", "data_set_types", "dsty_id"),
    ):
        result[table] = reference.rows(
            "openbis_prod",
            f"SELECT a.* FROM {table} a JOIN {types} t ON t.id=a.{key} WHERE t.code LIKE '{prefix}%' ORDER BY a.id",
        )
    result["events"] = reference.rows(
        "openbis_prod",
        f"SELECT id,event_type,description,reason,pers_id_registerer,registration_timestamp,entity_type,identifiers,content FROM events WHERE identifiers LIKE '%{prefix}%' OR description LIKE '%{prefix}%' ORDER BY id",
    )
    return result


def run(args):
    if any(not path.is_absolute() for path in vars(args).values()):
        raise ValueError("Every input and output path must be absolute")
    if args.output.exists():
        raise ValueError("Select a fresh output directory to preserve previous observations")
    reference = CycleFixture(load_config(args.reference_config))
    profile = json.loads(args.profile.read_text())
    patch = json.loads(args.patch_manifest.read_text())
    before = verify_installed_reference(reference, profile, patch)
    labels = json.loads(
        reference.engine(
            ["inspect", "--format", "{{json .Config.Labels}}", reference.prefix + "-as"]
        ).stdout
    )
    epoch = int(labels["openmis.epoch"])
    roles = reference.rows(
        "postgres",
        "SELECT rolname FROM pg_roles WHERE rolcanlogin AND (rolname='fixture_owner' OR rolname ~ '^fixture_(legacy|openmis)_[0-9]+$')",
    )
    if labels["openmis.installation"] != reference.prefix or roles != [
        {"rolname": f"fixture_legacy_{epoch}"}
    ]:
        raise ValueError("The selected fixture must have only its active native writer")
    prefix = "OM_MODEL_LIFE_" + uuid.uuid4().hex[:12].upper()
    oracle = NativeOracle(reference, {"namespace": prefix}, client_directory="client")
    args.output.mkdir(mode=0o700, parents=True)
    report = {
        "format": "openmis.native-model-lifecycle/1",
        "state": "running",
        "fixture_only": True,
        "namespace": prefix,
        "oracle_sha256": digest(Path(__file__)),
        "native_before": before,
        "compatibility_certified": False,
    }
    (args.output / Path(__file__).name).write_bytes(Path(__file__).read_bytes())

    def retain(name):
        report[name] = snapshot(reference, prefix)
        write_json(args.output / "observations.json", report)

    oracle.token = reference.login()
    try:
        oracle.create(
            "createVocabularies",
            [
                dto(
                    "vocabulary.create.VocabularyCreation",
                    code=prefix,
                    description="Synthetic vocabulary",
                    urlTemplate="urn:openmis:fixture:" + prefix,
                    terms=[
                        dto("vocabulary.create.VocabularyTermCreation", code="ONE", label="One"),
                        dto(
                            "vocabulary.create.VocabularyTermCreation",
                            code="TWO",
                            label="Two",
                            official=False,
                        ),
                    ],
                )
            ],
        )
        oracle.create(
            "createPropertyTypes",
            [
                dto(
                    "property.create.PropertyTypeCreation",
                    code=prefix + "_COUNT",
                    label="Count",
                    description="Synthetic count",
                    dataType="INTEGER",
                    metaData={"fixture": "retained", "custom_widget": "Word Processor"},
                ),
                dto(
                    "property.create.PropertyTypeCreation",
                    code=prefix + "_STAGE",
                    label="Stage",
                    description="Synthetic controlled stage",
                    dataType="CONTROLLEDVOCABULARY",
                    vocabularyId=dto("vocabulary.id.VocabularyPermId", permId=prefix),
                ),
            ],
        )
        entities = (
            ("sample", "Sample", "SAMPLE", "OBJECT"),
            ("experiment", "Experiment", "EXPERIMENT", "COLLECTION"),
            ("dataset", "DataSet", "DATA_SET", "DATASET"),
        )
        for module, name, _, suffix in entities:
            oracle.create(
                f"create{name}Types",
                [
                    dto(
                        f"{module}.create.{name}TypeCreation",
                        code=prefix + "_" + suffix,
                        description="Synthetic type",
                        propertyAssignments=[
                            dto(
                                "property.create.PropertyAssignmentCreation",
                                propertyTypeId=dto(
                                    "property.id.PropertyTypePermId", permId=prefix + "_" + prop
                                ),
                                ordinal=6 if prop == "COUNT" else None,
                                mandatory=prop == "COUNT",
                                unique=prop == "COUNT",
                                section="First section",
                            )
                            for prop in ("COUNT", "STAGE")
                        ],
                    )
                ],
            )
        retain("created")
        oracle.create(
            "updatePropertyTypes",
            [
                dto(
                    "property.update.PropertyTypeUpdate",
                    typeId=dto("property.id.PropertyTypePermId", permId=prefix + "_COUNT"),
                    label=field("Updated count"),
                    description=field("Updated description"),
                    dataType="VARCHAR",
                )
            ],
        )
        for module, name, kind, suffix in entities:
            oracle.create(
                f"update{name}Types",
                [
                    dto(
                        f"{module}.update.{name}TypeUpdate",
                        typeId=type_id(prefix + "_" + suffix, kind),
                        description=field("Updated type"),
                    )
                ],
            )
        retain("updated")
        for module, name, kind, suffix in entities:
            oracle.create(
                f"update{name}Types",
                [
                    dto(
                        f"{module}.update.{name}TypeUpdate",
                        typeId=type_id(prefix + "_" + suffix, kind),
                        propertyAssignments=dto(
                            "entitytype.update.PropertyAssignmentListUpdateValue",
                            forceRemovingAssignments=False,
                            actions=[
                                dto(
                                    "common.update.ListUpdateActionSet",
                                    items=[
                                        dto(
                                            "property.create.PropertyAssignmentCreation",
                                            propertyTypeId=dto(
                                                "property.id.PropertyTypePermId",
                                                permId=prefix + "_" + prop,
                                            ),
                                            ordinal=i + 3,
                                            mandatory=False,
                                            section="Updated section",
                                            showInEditView=True,
                                            showRawValueInForms=True,
                                            unique=prop != "COUNT",
                                        )
                                        for i, prop in enumerate(("COUNT", "STAGE"))
                                    ],
                                )
                            ],
                        ),
                    )
                ],
            )
        oracle.create(
            "updateVocabularies",
            [
                dto(
                    "vocabulary.update.VocabularyUpdate",
                    vocabularyId=dto("vocabulary.id.VocabularyPermId", permId=prefix),
                    description=field("Updated vocabulary"),
                    urlTemplate=field("urn:openmis:fixture:updated:" + prefix),
                )
            ],
        )
        retain("assignments_and_vocabulary_updated")
        report["official_demotion"] = oracle.request(
            "updateVocabularyTerms",
            [
                oracle.token,
                [
                    dto(
                        "vocabulary.update.VocabularyTermUpdate",
                        vocabularyTermId=dto(
                            "vocabulary.id.VocabularyTermPermId", vocabularyCode=prefix, code="ONE"
                        ),
                        label=field("Updated term"),
                        description=field("Updated term description"),
                        official=field(False),
                    )
                ],
            ],
            observe=True,
        )
        if (
            report["official_demotion"]["accepted"]
            or "cannot be updated to be unofficial"
            not in report["official_demotion"]["error"]["message"]
        ):
            raise RuntimeError("Official term demotion differs from the native observation")
        retain("official_demotion_rejected")
        oracle.create(
            "updateVocabularyTerms",
            [
                dto(
                    "vocabulary.update.VocabularyTermUpdate",
                    vocabularyTermId=dto(
                        "vocabulary.id.VocabularyTermPermId", vocabularyCode=prefix, code="ONE"
                    ),
                    label=field("Updated term"),
                    description=field("Updated term description"),
                ),
                dto(
                    "vocabulary.update.VocabularyTermUpdate",
                    vocabularyTermId=dto(
                        "vocabulary.id.VocabularyTermPermId", vocabularyCode=prefix, code="TWO"
                    ),
                    official=field(True),
                ),
            ],
        )
        retain("assignments_and_terms_updated")
        oracle.request(
            "deleteVocabularyTerms",
            [
                oracle.token,
                [dto("vocabulary.id.VocabularyTermPermId", vocabularyCode=prefix, code="TWO")],
                dto("vocabulary.delete.VocabularyTermDeletionOptions", reason="Synthetic term"),
            ],
        )
        retain("term_deleted")
        # Delete only the newly created types. Native cascades must be observed,
        # including any history/events, rather than guessed from foreign keys.
        for module, name, kind, suffix in entities:
            oracle.request(
                f"delete{name}Types",
                [
                    oracle.token,
                    [type_id(prefix + "_" + suffix, kind)],
                    dto(f"{module}.delete.{name}TypeDeletionOptions", reason="Synthetic lifecycle"),
                ],
            )
        retain("types_deleted")
        oracle.request(
            "deletePropertyTypes",
            [
                oracle.token,
                [
                    dto("property.id.PropertyTypePermId", permId=prefix + "_" + prop)
                    for prop in ("COUNT", "STAGE")
                ],
                dto("property.delete.PropertyTypeDeletionOptions", reason="Synthetic lifecycle"),
            ],
        )
        oracle.request(
            "deleteVocabularies",
            [
                oracle.token,
                [dto("vocabulary.id.VocabularyPermId", permId=prefix)],
                dto("vocabulary.delete.VocabularyDeletionOptions", reason="Synthetic lifecycle"),
            ],
        )
        retain("definitions_deleted")
        report["native_after"] = verify_installed_reference(reference, profile, patch)
        report["state"] = "observed"
        write_json(args.output / "observations.json", report)
    except Exception:
        report["state"] = "failed"
        write_json(args.output / "observations.json", report)
        raise
    finally:
        reference.rpc("logout", [oracle.token])
    print("Observed synthetic native metadata creation, update and deletion; no certification")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("reference-config", "profile", "patch-manifest", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    try:
        run(args)
    except (ValueError, RuntimeError, OSError) as error:
        parser.exit(1, f"Native metadata lifecycle observation failed: {error}\n")


if __name__ == "__main__":
    main()
