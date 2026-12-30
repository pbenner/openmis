"""Generated contract models. Regenerate with tools/generate_python_models.py."""

from __future__ import annotations

from dataclasses import dataclass
from dataclasses import field as dc_field
from decimal import Decimal
from typing import ClassVar, Literal, TypeAlias, Union

from ._model import UNSET, JsonValue, Model, UnsetType


@dataclass(frozen=True, kw_only=True)
class ModelBundle(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#"
    format: Literal["openmis.model/1"] = dc_field(repr=True, metadata={"wire": "format"})
    package: BundlePackage = dc_field(repr=True, metadata={"wire": "package"})
    provenance: BundleProvenance = dc_field(repr=True, metadata={"wire": "provenance"})
    requiredCapabilities: list[BundleCapability] = dc_field(
        repr=True, metadata={"wire": "requiredCapabilities"}
    )
    dependencies: list[BundleDependency] = dc_field(repr=True, metadata={"wire": "dependencies"})
    inventory: BundleInventory = dc_field(repr=True, metadata={"wire": "inventory"})
    definitions: ModelBundleDefinitions = dc_field(repr=True, metadata={"wire": "definitions"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class ModelBundleDefinitions(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/properties/definitions"
    entityTypes: list[BundleEntityType] = dc_field(repr=True, metadata={"wire": "entityTypes"})
    propertyDefinitions: list[BundlePropertyDefinition] = dc_field(
        repr=True, metadata={"wire": "propertyDefinitions"}
    )
    propertyAssignments: list[BundlePropertyAssignment] = dc_field(
        repr=True, metadata={"wire": "propertyAssignments"}
    )
    vocabularies: list[BundleVocabulary] = dc_field(repr=True, metadata={"wire": "vocabularies"})
    vocabularyTerms: list[BundleVocabularyTerm] = dc_field(
        repr=True, metadata={"wire": "vocabularyTerms"}
    )
    behaviorReferences: list[BundleBehaviorReference] = dc_field(
        repr=True, metadata={"wire": "behaviorReferences"}
    )


@dataclass(frozen=True, kw_only=True)
class EntityRef(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/EntityRef"
    kind: EntityKind = dc_field(repr=True, metadata={"wire": "kind"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})


@dataclass(frozen=True, kw_only=True)
class Placement(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Placement"
    kind: Literal["shared", "space", "project", "collection", "object"] = dc_field(
        repr=True, metadata={"wire": "kind"}
    )
    parent_id: Id | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "parent_id"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant1(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/0"
    kind: Literal["text"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/1"
    kind: Literal["multiline_text"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant3(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/2"
    kind: Literal["integer"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: IntegerString = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant4(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/3"
    kind: Literal["real"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: RealString = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant5(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/4"
    kind: Literal["boolean"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: bool = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant6(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/5"
    kind: Literal["date"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant7(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/6"
    kind: Literal["timestamp"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Timestamp = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant8(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/7"
    kind: Literal["hyperlink"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant9(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/8"
    kind: Literal["xml"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant10(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/9"
    kind: Literal["json"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: JsonText = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant11(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/10"
    kind: Literal["vocabulary"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: ScalarValueVariant11Value = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant11Value(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/ScalarValue/oneOf/10/properties/value"
    )
    vocabulary_code: str = dc_field(repr=True, metadata={"wire": "vocabulary_code"})
    term_code: str = dc_field(repr=True, metadata={"wire": "term_code"})


@dataclass(frozen=True, kw_only=True)
class ScalarValueVariant12(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ScalarValue/oneOf/11"
    kind: Literal["object"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: EntityRef = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class PropertyValueVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PropertyValue/oneOf/1"
    kind: Literal["array"] = dc_field(repr=True, metadata={"wire": "kind"})
    element_kind: Literal[
        "text",
        "multiline_text",
        "integer",
        "real",
        "boolean",
        "date",
        "timestamp",
        "hyperlink",
        "xml",
        "json",
        "vocabulary",
        "object",
    ] = dc_field(repr=True, metadata={"wire": "element_kind"})
    values: list[ScalarValue | None] = dc_field(repr=True, metadata={"wire": "values"})


@dataclass(frozen=True, kw_only=True)
class Attribution(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Attribution"
    actor_id: Id | None = dc_field(repr=True, metadata={"wire": "actor_id"})
    at: Timestamp | None = dc_field(repr=True, metadata={"wire": "at"})


@dataclass(frozen=True, kw_only=True)
class Entity(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Entity"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    kind: EntityKind = dc_field(repr=True, metadata={"wire": "kind"})
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    display_name: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "display_name"}
    )
    description: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    type_code: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "type_code"}
    )
    placement: Placement | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "placement"}
    )
    properties: Properties = dc_field(repr=True, metadata={"wire": "properties"})
    lifecycle: str = dc_field(repr=True, metadata={"wire": "lifecycle"})
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    created: Attribution | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "created"}
    )
    modified: Attribution | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "modified"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class CreateEntityRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateEntityRequest"
    code: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "code"})
    type_code: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "type_code"})
    description: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    placement: Placement | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "placement"}
    )
    properties: Properties | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "properties"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    process_context: ProcessSubmissionContext | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "process_context"}
    )


@dataclass(frozen=True, kw_only=True)
class UpdateEntityRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/UpdateEntityRequest"
    code: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "code"})
    description: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    placement: Placement | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "placement"}
    )
    properties: Properties | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "properties"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    process_context: ProcessSubmissionContext | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "process_context"}
    )


@dataclass(frozen=True, kw_only=True)
class RestoreEntityRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/RestoreEntityRequest"
    reason: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "reason"})
    placement: Placement | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "placement"}
    )


@dataclass(frozen=True, kw_only=True)
class LifecycleRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/LifecycleRequest"
    action: Literal["archive", "unarchive"] = dc_field(repr=True, metadata={"wire": "action"})
    reason: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "reason"})


@dataclass(frozen=True, kw_only=True)
class Relation(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Relation"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    kind: RelationKind = dc_field(repr=True, metadata={"wire": "kind"})
    source: EntityRef = dc_field(repr=True, metadata={"wire": "source"})
    target: EntityRef = dc_field(repr=True, metadata={"wire": "target"})
    property_code: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "property_code"}
    )


@dataclass(frozen=True, kw_only=True)
class CreateRelationRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateRelationRequest"
    kind: RelationKind = dc_field(repr=True, metadata={"wire": "kind"})
    source: EntityRef = dc_field(repr=True, metadata={"wire": "source"})
    target: EntityRef = dc_field(repr=True, metadata={"wire": "target"})
    property_code: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "property_code"}
    )


@dataclass(frozen=True, kw_only=True)
class HistoryEntry(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/HistoryEntry"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    entity: EntityRef = dc_field(repr=True, metadata={"wire": "entity"})
    actor_id: Id | None = dc_field(repr=True, metadata={"wire": "actor_id"})
    at: Timestamp = dc_field(repr=True, metadata={"wire": "at"})
    action: str = dc_field(repr=True, metadata={"wire": "action"})
    changes: list[HistoryEntryChangesItem] = dc_field(repr=True, metadata={"wire": "changes"})
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class HistoryEntryChangesItem(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/HistoryEntry/properties/changes/items"
    )
    path: str = dc_field(repr=True, metadata={"wire": "path"})
    before: PropertyValue | None = dc_field(repr=True, metadata={"wire": "before"})
    after: PropertyValue | None = dc_field(repr=True, metadata={"wire": "after"})


@dataclass(frozen=True, kw_only=True)
class FieldError(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/FieldError"
    path: str = dc_field(repr=True, metadata={"wire": "path"})
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    message: str = dc_field(repr=True, metadata={"wire": "message"})


@dataclass(frozen=True, kw_only=True)
class Problem(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Problem"
    type: str = dc_field(repr=True, metadata={"wire": "type"})
    title: str = dc_field(repr=True, metadata={"wire": "title"})
    status: int = dc_field(repr=True, metadata={"wire": "status"})
    detail: str = dc_field(repr=True, metadata={"wire": "detail"})
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    trace_id: str = dc_field(repr=True, metadata={"wire": "trace_id"})
    field_errors: list[FieldError] = dc_field(repr=True, metadata={"wire": "field_errors"})
    operation_id: Id | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "operation_id"}
    )
    current_revision: Revision | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "current_revision"}
    )
    retryable: bool | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "retryable"})


@dataclass(frozen=True, kw_only=True)
class PageInfo(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PageInfo"
    next_cursor: str | None = dc_field(repr=True, metadata={"wire": "next_cursor"})
    has_more: bool = dc_field(repr=True, metadata={"wire": "has_more"})
    index_status: Literal["ready", "rebuilding", "unavailable"] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "index_status"}
    )
    index_generation: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "index_generation"}
    )


@dataclass(frozen=True, kw_only=True)
class EntityPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/EntityPage"
    items: list[Entity] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class RelationPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/RelationPage"
    items: list[Relation] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class HistoryPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/HistoryPage"
    items: list[HistoryEntry] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class PropertyDefinition(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PropertyDefinition"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    datatype: str = dc_field(repr=True, metadata={"wire": "datatype"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    unit: str | None | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "unit"})
    vocabulary_code: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "vocabulary_code"}
    )
    reference_type_code: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "reference_type_code"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )
    label: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "label"})
    revision: Revision | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "revision"}
    )
    multivalued: bool | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "multivalued"}
    )


@dataclass(frozen=True, kw_only=True)
class PropertyAssignment(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PropertyAssignment"
    property_code: str = dc_field(repr=True, metadata={"wire": "property_code"})
    required: bool = dc_field(repr=True, metadata={"wire": "required"})
    multivalued: bool = dc_field(repr=True, metadata={"wire": "multivalued"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    section: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "section"})
    ordinal: UnsignedString | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "ordinal"}
    )
    editable: bool = dc_field(repr=True, metadata={"wire": "editable"})
    visible: bool = dc_field(repr=True, metadata={"wire": "visible"})
    inherited_from: str | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "inherited_from"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class EntityType(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/EntityType"
    kind: EntityKind = dc_field(repr=True, metadata={"wire": "kind"})
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    ancestry: list[str] = dc_field(repr=True, metadata={"wire": "ancestry"})
    assignments: list[PropertyAssignment] = dc_field(repr=True, metadata={"wire": "assignments"})
    required_behaviors: list[str] = dc_field(repr=True, metadata={"wire": "required_behaviors"})
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class Vocabulary(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Vocabulary"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class VocabularyTerm(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/VocabularyTerm"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    vocabulary_code: str = dc_field(repr=True, metadata={"wire": "vocabulary_code"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    ordinal: UnsignedString | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "ordinal"}
    )
    official: bool | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "official"})
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class TypePage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TypePage"
    items: list[EntityType] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class PropertyDefinitionPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PropertyDefinitionPage"
    items: list[PropertyDefinition] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class VocabularyPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/VocabularyPage"
    items: list[Vocabulary] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class VocabularyTermPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/VocabularyTermPage"
    items: list[VocabularyTerm] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class InstalledModel(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/InstalledModel"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    package_id: str = dc_field(repr=True, metadata={"wire": "package_id"})
    version: str = dc_field(repr=True, metadata={"wire": "version"})
    source_revision: str = dc_field(repr=True, metadata={"wire": "source_revision"})
    model_revision: Revision = dc_field(repr=True, metadata={"wire": "model_revision"})
    installed_at: Timestamp = dc_field(repr=True, metadata={"wire": "installed_at"})
    installed_by: Id = dc_field(repr=True, metadata={"wire": "installed_by"})
    required_capabilities: list[str] = dc_field(
        repr=True, metadata={"wire": "required_capabilities"}
    )


@dataclass(frozen=True, kw_only=True)
class ModelChange(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ModelChange"
    kind: Literal["addition", "equivalent", "update", "conflict", "dependency"] = dc_field(
        repr=True, metadata={"wire": "kind"}
    )
    definition_path: str = dc_field(repr=True, metadata={"wire": "definition_path"})
    description: str = dc_field(repr=True, metadata={"wire": "description"})
    affected_record_count: UnsignedString | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "affected_record_count"}
    )
    blocking: bool = dc_field(repr=True, metadata={"wire": "blocking"})


@dataclass(frozen=True, kw_only=True)
class ModelPreview(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ModelPreview"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    bundle_revision: str = dc_field(repr=True, metadata={"wire": "bundle_revision"})
    current_model_revision: Revision = dc_field(
        repr=True, metadata={"wire": "current_model_revision"}
    )
    expires_at: Timestamp = dc_field(repr=True, metadata={"wire": "expires_at"})
    changes: list[ModelChange] = dc_field(repr=True, metadata={"wire": "changes"})
    blockers: list[FieldError] = dc_field(repr=True, metadata={"wire": "blockers"})
    can_apply: bool = dc_field(repr=True, metadata={"wire": "can_apply"})
    source: ApprovedSchemaSource = dc_field(repr=True, metadata={"wire": "source"})


@dataclass(frozen=True, kw_only=True)
class PreviewModelRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PreviewModelRequest"
    source: ApprovedSchemaSource = dc_field(repr=True, metadata={"wire": "source"})
    expected_model_revision: Revision = dc_field(
        repr=True, metadata={"wire": "expected_model_revision"}
    )


@dataclass(frozen=True, kw_only=True)
class ApplyModelPreviewRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ApplyModelPreviewRequest"
    expected_model_revision: Revision = dc_field(
        repr=True, metadata={"wire": "expected_model_revision"}
    )
    bundle_revision: str = dc_field(repr=True, metadata={"wire": "bundle_revision"})


@dataclass(frozen=True, kw_only=True)
class ModelApplication(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ModelApplication"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    model_id: Id = dc_field(repr=True, metadata={"wire": "model_id"})
    preview_id: Id = dc_field(repr=True, metadata={"wire": "preview_id"})
    operation_id: Id = dc_field(repr=True, metadata={"wire": "operation_id"})
    source_revision: str = dc_field(repr=True, metadata={"wire": "source_revision"})
    model_revision: Revision = dc_field(repr=True, metadata={"wire": "model_revision"})
    actor_id: Id = dc_field(repr=True, metadata={"wire": "actor_id"})
    applied_at: Timestamp = dc_field(repr=True, metadata={"wire": "applied_at"})
    source: ApprovedSchemaSource = dc_field(repr=True, metadata={"wire": "source"})
    review_evidence: list[SchemaReviewEvidence] = dc_field(
        repr=True, metadata={"wire": "review_evidence"}
    )


@dataclass(frozen=True, kw_only=True)
class ModelPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ModelPage"
    items: list[InstalledModel] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class ModelApplicationPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ModelApplicationPage"
    items: list[ModelApplication] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class Identity(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Identity"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    user_name: str = dc_field(repr=True, metadata={"wire": "user_name"})
    display_name: str = dc_field(repr=True, metadata={"wire": "display_name"})
    provider_id: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "provider_id"}
    )
    provider_subject: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "provider_subject"}
    )
    active: bool = dc_field(repr=True, metadata={"wire": "active"})
    email: str | None | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "email"})


@dataclass(frozen=True, kw_only=True)
class CreateIdentityRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateIdentityRequest"
    user_name: str = dc_field(repr=True, metadata={"wire": "user_name"})
    display_name: str = dc_field(repr=True, metadata={"wire": "display_name"})
    provider_id: str = dc_field(repr=True, metadata={"wire": "provider_id"})
    provider_subject: str = dc_field(repr=True, metadata={"wire": "provider_subject"})
    email: str | None | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "email"})


@dataclass(frozen=True, kw_only=True)
class UpdateIdentityRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/UpdateIdentityRequest"
    display_name: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "display_name"}
    )
    active: bool | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "active"})
    email: str | None | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "email"})


@dataclass(frozen=True, kw_only=True)
class Group(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Group"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )


@dataclass(frozen=True, kw_only=True)
class GroupRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/GroupRequest"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )


@dataclass(frozen=True, kw_only=True)
class GroupPatch(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/GroupPatch"
    description: str = dc_field(repr=True, metadata={"wire": "description"})


@dataclass(frozen=True, kw_only=True)
class Membership(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Membership"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    group_id: Id = dc_field(repr=True, metadata={"wire": "group_id"})
    identity_id: Id = dc_field(repr=True, metadata={"wire": "identity_id"})


@dataclass(frozen=True, kw_only=True)
class CreateMembershipRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateMembershipRequest"
    identity_id: Id = dc_field(repr=True, metadata={"wire": "identity_id"})


@dataclass(frozen=True, kw_only=True)
class Subject(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Subject"
    kind: Literal["identity", "group"] = dc_field(repr=True, metadata={"wire": "kind"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})


@dataclass(frozen=True, kw_only=True)
class AccessScopeVariant1(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/AccessScope/oneOf/0"
    kind: Literal["instance"] = dc_field(repr=True, metadata={"wire": "kind"})


@dataclass(frozen=True, kw_only=True)
class AccessScopeVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/AccessScope/oneOf/1"
    kind: Literal["space", "project"] = dc_field(repr=True, metadata={"wire": "kind"})
    entity_id: Id = dc_field(repr=True, metadata={"wire": "entity_id"})


@dataclass(frozen=True, kw_only=True)
class Grant(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Grant"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    subject: Subject = dc_field(repr=True, metadata={"wire": "subject"})
    role: str = dc_field(repr=True, metadata={"wire": "role"})
    scope: AccessScope = dc_field(repr=True, metadata={"wire": "scope"})


@dataclass(frozen=True, kw_only=True)
class CreateGrantRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateGrantRequest"
    subject: Subject = dc_field(repr=True, metadata={"wire": "subject"})
    role: str = dc_field(repr=True, metadata={"wire": "role"})
    scope: AccessScope = dc_field(repr=True, metadata={"wire": "scope"})


@dataclass(frozen=True, kw_only=True)
class RoleDefinition(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/RoleDefinition"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    description: str = dc_field(repr=True, metadata={"wire": "description"})
    supported_scopes: list[Literal["instance", "space", "project"]] = dc_field(
        repr=True, metadata={"wire": "supported_scopes"}
    )
    actions: list[str] = dc_field(repr=True, metadata={"wire": "actions"})


@dataclass(frozen=True, kw_only=True)
class IdentityPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/IdentityPage"
    items: list[Identity] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class GroupPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/GroupPage"
    items: list[Group] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class MembershipPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/MembershipPage"
    items: list[Membership] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class GrantPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/GrantPage"
    items: list[Grant] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class RolePage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/RolePage"
    items: list[RoleDefinition] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class AuthProvider(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/AuthProvider"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    modes: list[Literal["browser_redirect", "device_code", "credentials"]] = dc_field(
        repr=True, metadata={"wire": "modes"}
    )


@dataclass(frozen=True, kw_only=True)
class AuthProviderList(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/AuthProviderList"
    items: list[AuthProvider] = dc_field(repr=True, metadata={"wire": "items"})


@dataclass(frozen=True, kw_only=True)
class Session(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Session"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    identity: Identity = dc_field(repr=True, metadata={"wire": "identity"})
    expires_at: Timestamp = dc_field(repr=True, metadata={"wire": "expires_at"})
    mode: Literal["cookie", "bearer"] = dc_field(repr=True, metadata={"wire": "mode"})
    access_token: str | UnsetType = dc_field(
        default=UNSET, repr=False, metadata={"wire": "access_token"}
    )


@dataclass(frozen=True, kw_only=True)
class LoginChallenge(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/LoginChallenge"
    challenge_id: Id = dc_field(repr=True, metadata={"wire": "challenge_id"})
    provider_id: str = dc_field(repr=True, metadata={"wire": "provider_id"})
    mode: Literal["browser_redirect", "device_code"] = dc_field(
        repr=True, metadata={"wire": "mode"}
    )
    authorization_url: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "authorization_url"}
    )
    user_code: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "user_code"})
    verification_uri: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "verification_uri"}
    )
    expires_at: Timestamp = dc_field(repr=True, metadata={"wire": "expires_at"})
    poll_after_seconds: int | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "poll_after_seconds"}
    )


@dataclass(frozen=True, kw_only=True)
class CreateSessionRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateSessionRequest"
    provider_id: str = dc_field(repr=True, metadata={"wire": "provider_id"})
    mode: Literal["browser_redirect", "device_code", "credentials"] = dc_field(
        repr=True, metadata={"wire": "mode"}
    )
    user_name: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "user_name"})
    password: str | UnsetType = dc_field(default=UNSET, repr=False, metadata={"wire": "password"})
    redirect_uri: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "redirect_uri"}
    )
    session_mode: Literal["cookie", "bearer"] = dc_field(
        repr=True, metadata={"wire": "session_mode"}
    )


@dataclass(frozen=True, kw_only=True)
class CompleteSessionRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CompleteSessionRequest"
    challenge_id: Id = dc_field(repr=True, metadata={"wire": "challenge_id"})
    provider_response: dict[str, str] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "provider_response"}
    )


@dataclass(frozen=True, kw_only=True)
class CompatibilityIssue(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CompatibilityIssue"
    code: str = dc_field(repr=True, metadata={"wire": "code"})
    severity: Literal["blocker", "warning", "information"] = dc_field(
        repr=True, metadata={"wire": "severity"}
    )
    resource: str = dc_field(repr=True, metadata={"wire": "resource"})
    description: str = dc_field(repr=True, metadata={"wire": "description"})
    remediation: str = dc_field(repr=True, metadata={"wire": "remediation"})


@dataclass(frozen=True, kw_only=True)
class CompatibilityReport(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CompatibilityReport"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    created_at: Timestamp = dc_field(repr=True, metadata={"wire": "created_at"})
    release: str = dc_field(repr=True, metadata={"wire": "release"})
    release_bundle_sha256: str | None = dc_field(
        repr=True, metadata={"wire": "release_bundle_sha256"}
    )
    source_commit: str | None = dc_field(repr=True, metadata={"wire": "source_commit"})
    database_revision: str = dc_field(repr=True, metadata={"wire": "database_revision"})
    schema_manifest_id: str = dc_field(repr=True, metadata={"wire": "schema_manifest_id"})
    storage_manifest_id: str = dc_field(repr=True, metadata={"wire": "storage_manifest_id"})
    state: Literal["compatible", "incompatible", "incomplete"] = dc_field(
        repr=True, metadata={"wire": "state"}
    )
    issues: list[CompatibilityIssue] = dc_field(repr=True, metadata={"wire": "issues"})
    certified_capabilities: list[str] = dc_field(
        repr=True, metadata={"wire": "certified_capabilities"}
    )


@dataclass(frozen=True, kw_only=True)
class CompatibilityAssessmentRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CompatibilityAssessmentRequest"
    profile_id: str = dc_field(repr=True, metadata={"wire": "profile_id"})
    include_storage: bool | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "include_storage"}
    )


@dataclass(frozen=True, kw_only=True)
class Handover(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Handover"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    target_family: Literal["openbis", "openmis"] = dc_field(
        repr=True, metadata={"wire": "target_family"}
    )
    epoch: UnsignedString = dc_field(repr=True, metadata={"wire": "epoch"})
    state: Literal[
        "legacy_active",
        "draining_legacy",
        "legacy_fenced",
        "openmis_verifying",
        "openmis_active",
        "draining_openmis",
        "openmis_fenced",
        "legacy_verifying",
        "blocked",
    ] = dc_field(repr=True, metadata={"wire": "state"})
    required_checks: list[str] = dc_field(repr=True, metadata={"wire": "required_checks"})
    completed_checks: list[str] = dc_field(repr=True, metadata={"wire": "completed_checks"})
    blocking_reasons: list[str] = dc_field(repr=True, metadata={"wire": "blocking_reasons"})
    updated_at: Timestamp = dc_field(repr=True, metadata={"wire": "updated_at"})


@dataclass(frozen=True, kw_only=True)
class CreateHandoverRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateHandoverRequest"
    target_family: Literal["openbis", "openmis"] = dc_field(
        repr=True, metadata={"wire": "target_family"}
    )
    expected_epoch: UnsignedString = dc_field(repr=True, metadata={"wire": "expected_epoch"})
    compatibility_report_id: Id = dc_field(repr=True, metadata={"wire": "compatibility_report_id"})


@dataclass(frozen=True, kw_only=True)
class HandoverEvidence(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/HandoverEvidence"
    check: str = dc_field(repr=True, metadata={"wire": "check"})
    observed_value: str = dc_field(repr=True, metadata={"wire": "observed_value"})
    evidence_ref: str = dc_field(repr=True, metadata={"wire": "evidence_ref"})
    observed_at: Timestamp = dc_field(repr=True, metadata={"wire": "observed_at"})


@dataclass(frozen=True, kw_only=True)
class UpdateHandoverRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/UpdateHandoverRequest"
    action: Literal["record_evidence", "advance", "abort_before_activation"] = dc_field(
        repr=True, metadata={"wire": "action"}
    )
    evidence: list[HandoverEvidence] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "evidence"}
    )
    reason: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "reason"})


@dataclass(frozen=True, kw_only=True)
class Capabilities(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Capabilities"
    api_version: str = dc_field(repr=True, metadata={"wire": "api_version"})
    server_version: str = dc_field(repr=True, metadata={"wire": "server_version"})
    installation_id: Id = dc_field(repr=True, metadata={"wire": "installation_id"})
    active_family: Literal["openbis", "openmis", "none"] = dc_field(
        repr=True, metadata={"wire": "active_family"}
    )
    write_mode: Literal["enabled", "read_only", "blocked"] = dc_field(
        repr=True, metadata={"wire": "write_mode"}
    )
    epoch: UnsignedString = dc_field(repr=True, metadata={"wire": "epoch"})
    entity_kinds: list[EntityKind] = dc_field(repr=True, metadata={"wire": "entity_kinds"})
    property_kinds: list[str] = dc_field(repr=True, metadata={"wire": "property_kinds"})
    operations: list[str] = dc_field(repr=True, metadata={"wire": "operations"})
    features: list[str] = dc_field(repr=True, metadata={"wire": "features"})
    search_index_state: Literal["ready", "rebuilding", "unavailable"] = dc_field(
        repr=True, metadata={"wire": "search_index_state"}
    )
    model_revision: Revision = dc_field(repr=True, metadata={"wire": "model_revision"})
    max_page_size: Literal[200] = dc_field(repr=True, metadata={"wire": "max_page_size"})
    transfer_chunk_bytes: Literal[8388608] = dc_field(
        repr=True, metadata={"wire": "transfer_chunk_bytes"}
    )
    compatibility_profiles: list[CompatibilityProfileSummary] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "compatibility_profiles"}
    )


@dataclass(frozen=True, kw_only=True)
class DatasetFile(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/DatasetFile"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    dataset_id: Id = dc_field(repr=True, metadata={"wire": "dataset_id"})
    logical_path: str = dc_field(repr=True, metadata={"wire": "logical_path"})
    size_bytes: UnsignedString | None = dc_field(repr=True, metadata={"wire": "size_bytes"})
    sha256: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "sha256"})
    availability: Literal["available", "unavailable", "external", "archived"] = dc_field(
        repr=True, metadata={"wire": "availability"}
    )
    directory: bool | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "directory"})
    native_metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "native_metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class EntityFile(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/EntityFile"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    owner: EntityRef = dc_field(repr=True, metadata={"wire": "owner"})
    parent_id: Id | None = dc_field(repr=True, metadata={"wire": "parent_id"})
    name: str = dc_field(repr=True, metadata={"wire": "name"})
    logical_path: str = dc_field(repr=True, metadata={"wire": "logical_path"})
    kind: Literal["file", "directory"] = dc_field(repr=True, metadata={"wire": "kind"})
    version: Revision = dc_field(repr=True, metadata={"wire": "version"})
    size_bytes: UnsignedString | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "size_bytes"}
    )
    state: Literal["active", "trashed", "unavailable"] = dc_field(
        repr=True, metadata={"wire": "state"}
    )
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )
    annotation_modified: Attribution | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "annotation_modified"}
    )
    modified: Attribution | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "modified"}
    )


@dataclass(frozen=True, kw_only=True)
class CreateDirectoryRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateDirectoryRequest"
    owner: EntityRef = dc_field(repr=True, metadata={"wire": "owner"})
    parent_id: Id | None = dc_field(repr=True, metadata={"wire": "parent_id"})
    name: str = dc_field(repr=True, metadata={"wire": "name"})


@dataclass(frozen=True, kw_only=True)
class UpdateEntityFileRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/UpdateEntityFileRequest"
    description: str | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "description"}
    )
    metadata: JsonText | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "metadata"}
    )


@dataclass(frozen=True, kw_only=True)
class MoveCopyFileRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/MoveCopyFileRequest"
    destination_owner: EntityRef = dc_field(repr=True, metadata={"wire": "destination_owner"})
    destination_parent_id: Id | None = dc_field(
        repr=True, metadata={"wire": "destination_parent_id"}
    )
    name: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "name"})


@dataclass(frozen=True, kw_only=True)
class RestoreFileRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/RestoreFileRequest"
    destination_parent_id: Id | None | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "destination_parent_id"}
    )
    name: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "name"})


@dataclass(frozen=True, kw_only=True)
class Snapshot(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Snapshot"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    owner: EntityRef = dc_field(repr=True, metadata={"wire": "owner"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})
    created: Attribution = dc_field(repr=True, metadata={"wire": "created"})
    file_count: UnsignedString = dc_field(repr=True, metadata={"wire": "file_count"})


@dataclass(frozen=True, kw_only=True)
class CreateSnapshotRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateSnapshotRequest"
    label: str = dc_field(repr=True, metadata={"wire": "label"})


@dataclass(frozen=True, kw_only=True)
class SnapshotEntry(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SnapshotEntry"
    logical_path: str = dc_field(repr=True, metadata={"wire": "logical_path"})
    file_id: Id = dc_field(repr=True, metadata={"wire": "file_id"})
    file_version: Revision = dc_field(repr=True, metadata={"wire": "file_version"})
    size_bytes: UnsignedString = dc_field(repr=True, metadata={"wire": "size_bytes"})


@dataclass(frozen=True, kw_only=True)
class DatasetFilePage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/DatasetFilePage"
    items: list[DatasetFile] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})
    storage: DatasetStorageView | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "storage"}
    )


@dataclass(frozen=True, kw_only=True)
class EntityFilePage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/EntityFilePage"
    items: list[EntityFile] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class SnapshotPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SnapshotPage"
    items: list[Snapshot] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class SnapshotEntryPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SnapshotEntryPage"
    items: list[SnapshotEntry] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class TransferTargetVariant1(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferTarget/oneOf/0"
    kind: Literal["dataset_registration"] = dc_field(repr=True, metadata={"wire": "kind"})
    owner: EntityRef = dc_field(repr=True, metadata={"wire": "owner"})
    type_code: str = dc_field(repr=True, metadata={"wire": "type_code"})
    properties: Properties = dc_field(repr=True, metadata={"wire": "properties"})
    process_context: ProcessSubmissionContext | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "process_context"}
    )


@dataclass(frozen=True, kw_only=True)
class TransferTargetVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferTarget/oneOf/1"
    kind: Literal["entity_files"] = dc_field(repr=True, metadata={"wire": "kind"})
    owner: EntityRef = dc_field(repr=True, metadata={"wire": "owner"})
    parent_id: Id | None = dc_field(repr=True, metadata={"wire": "parent_id"})


@dataclass(frozen=True, kw_only=True)
class TransferTargetVariant3(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferTarget/oneOf/2"
    kind: Literal["entity_file_replacement"] = dc_field(repr=True, metadata={"wire": "kind"})
    file_id: Id = dc_field(repr=True, metadata={"wire": "file_id"})
    expected_revision: Revision = dc_field(repr=True, metadata={"wire": "expected_revision"})


@dataclass(frozen=True, kw_only=True)
class TransferFileInput(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferFileInput"
    file_key: str = dc_field(repr=True, metadata={"wire": "file_key"})
    logical_path: str = dc_field(repr=True, metadata={"wire": "logical_path"})
    size_bytes: UnsignedString = dc_field(repr=True, metadata={"wire": "size_bytes"})


@dataclass(frozen=True, kw_only=True)
class TransferFile(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferFile"
    file_key: str = dc_field(repr=True, metadata={"wire": "file_key"})
    logical_path: str = dc_field(repr=True, metadata={"wire": "logical_path"})
    size_bytes: UnsignedString = dc_field(repr=True, metadata={"wire": "size_bytes"})
    first_chunk_index: UnsignedString = dc_field(repr=True, metadata={"wire": "first_chunk_index"})
    chunk_count: UnsignedString = dc_field(repr=True, metadata={"wire": "chunk_count"})
    sha256: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "sha256"})


@dataclass(frozen=True, kw_only=True)
class CreateTransferRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CreateTransferRequest"
    target: TransferTarget = dc_field(repr=True, metadata={"wire": "target"})
    files: list[TransferFileInput] = dc_field(repr=True, metadata={"wire": "files"})


@dataclass(frozen=True, kw_only=True)
class Transfer(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Transfer"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    target: TransferTarget = dc_field(repr=True, metadata={"wire": "target"})
    state: Literal[
        "created",
        "uploading",
        "staged",
        "publishing",
        "committed",
        "cancelled",
        "expired",
        "failed",
    ] = dc_field(repr=True, metadata={"wire": "state"})
    chunk_bytes: Literal[8388608] = dc_field(repr=True, metadata={"wire": "chunk_bytes"})
    files: list[TransferFile] = dc_field(repr=True, metadata={"wire": "files"})
    received_chunks: UnsignedString = dc_field(repr=True, metadata={"wire": "received_chunks"})
    expires_at: Timestamp = dc_field(repr=True, metadata={"wire": "expires_at"})
    operation_id: Id | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "operation_id"}
    )
    published_resources: list[TransferPublishedResourcesItem] = dc_field(
        repr=True, metadata={"wire": "published_resources"}
    )


@dataclass(frozen=True, kw_only=True)
class TransferPublishedResourcesItem(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/Transfer/properties/published_resources/items"
    )
    kind: Literal["dataset", "entity_file"] = dc_field(repr=True, metadata={"wire": "kind"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})


@dataclass(frozen=True, kw_only=True)
class TransferChunk(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferChunk"
    index: UnsignedString = dc_field(repr=True, metadata={"wire": "index"})
    file_key: str = dc_field(repr=True, metadata={"wire": "file_key"})
    file_offset_bytes: UnsignedString = dc_field(repr=True, metadata={"wire": "file_offset_bytes"})
    size_bytes: UnsignedString = dc_field(repr=True, metadata={"wire": "size_bytes"})
    sha256: str = dc_field(repr=True, metadata={"wire": "sha256"})
    received_at: Timestamp = dc_field(repr=True, metadata={"wire": "received_at"})


@dataclass(frozen=True, kw_only=True)
class TransferChunkPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TransferChunkPage"
    items: list[TransferChunk] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class FinalizeTransferRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/FinalizeTransferRequest"
    manifest_revision: Revision = dc_field(repr=True, metadata={"wire": "manifest_revision"})
    file_checksums: list[FinalizeTransferRequestFileChecksumsItem] = dc_field(
        repr=True, metadata={"wire": "file_checksums"}
    )


@dataclass(frozen=True, kw_only=True)
class FinalizeTransferRequestFileChecksumsItem(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/FinalizeTransferRequest/properties/file_checksums/items"
    )
    file_key: str = dc_field(repr=True, metadata={"wire": "file_key"})
    sha256: str = dc_field(repr=True, metadata={"wire": "sha256"})


@dataclass(frozen=True, kw_only=True)
class DeletionResult(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/DeletionResult"
    target_type: str = dc_field(repr=True, metadata={"wire": "target_type"})
    target_id: Id = dc_field(repr=True, metadata={"wire": "target_id"})
    purged: bool = dc_field(repr=True, metadata={"wire": "purged"})


@dataclass(frozen=True, kw_only=True)
class OperationStatusResult(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationStatusResult"
    operation_id: Id = dc_field(repr=True, metadata={"wire": "operation_id"})
    state: OperationState = dc_field(repr=True, metadata={"wire": "state"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant1(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/0"
    kind: Literal["entity"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Entity = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/1"
    kind: Literal["relation"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Relation = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant3(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/2"
    kind: Literal["model_preview"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: ModelPreview = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant4(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/3"
    kind: Literal["model_application"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: ModelApplication = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant5(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/4"
    kind: Literal["identity"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Identity = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant6(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/5"
    kind: Literal["group"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Group = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant7(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/6"
    kind: Literal["membership"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Membership = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant8(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/7"
    kind: Literal["grant"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Grant = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant9(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/8"
    kind: Literal["compatibility_report"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: CompatibilityReport = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant10(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/9"
    kind: Literal["handover"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Handover = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant11(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/10"
    kind: Literal["transfer"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Transfer = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant12(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/11"
    kind: Literal["entity_file"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: EntityFile = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant13(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/12"
    kind: Literal["snapshot"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: Snapshot = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant14(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/13"
    kind: Literal["deletion"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: DeletionResult = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant15(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/14"
    kind: Literal["operation_status"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: OperationStatusResult = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant16(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/15"
    kind: Literal["process"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: ProcessDefinition = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class OperationResultVariant17(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationResult/oneOf/16"
    kind: Literal["schema_proposal"] = dc_field(repr=True, metadata={"wire": "kind"})
    value: SchemaProposal = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class Operation(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Operation"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    operation_id: str = dc_field(repr=True, metadata={"wire": "operation_id"})
    state: OperationState = dc_field(repr=True, metadata={"wire": "state"})
    accepted_at: Timestamp = dc_field(repr=True, metadata={"wire": "accepted_at"})
    updated_at: Timestamp = dc_field(repr=True, metadata={"wire": "updated_at"})
    progress: OperationProgress | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "progress"}
    )
    result: OperationResult | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "result"}
    )
    error: Problem | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "error"})
    cancellable: bool = dc_field(repr=True, metadata={"wire": "cancellable"})
    result_pruned: bool | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "result_pruned"}
    )
    result_identity: OperationResultIdentity | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "result_identity"}
    )


@dataclass(frozen=True, kw_only=True)
class OperationProgress(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Operation/properties/progress"
    completed: UnsignedString = dc_field(repr=True, metadata={"wire": "completed"})
    total: UnsignedString | None = dc_field(repr=True, metadata={"wire": "total"})
    unit: str = dc_field(repr=True, metadata={"wire": "unit"})


@dataclass(frozen=True, kw_only=True)
class OperationResultIdentity(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/Operation/properties/result_identity"
    )
    kind: str = dc_field(repr=True, metadata={"wire": "kind"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "revision"}
    )


@dataclass(frozen=True, kw_only=True)
class OperationPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/OperationPage"
    items: list[Operation] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class CancelOperationRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CancelOperationRequest"
    reason: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "reason"})


@dataclass(frozen=True, kw_only=True)
class Health(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/Health"
    status: Literal["ok", "degraded", "unavailable"] = dc_field(
        repr=True, metadata={"wire": "status"}
    )
    version: str = dc_field(repr=True, metadata={"wire": "version"})


@dataclass(frozen=True, kw_only=True)
class TypedFilter(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/TypedFilter"
    kind: Literal["predicate"] = dc_field(repr=True, metadata={"wire": "kind"})
    field: str = dc_field(repr=True, metadata={"wire": "field"})
    operator: Literal[
        "eq", "ne", "in", "lt", "lte", "gt", "gte", "contains", "starts_with", "is_set", "is_null"
    ] = dc_field(repr=True, metadata={"wire": "operator"})
    value: PropertyValue | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "value"}
    )
    values: list[PropertyValue] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "values"}
    )


@dataclass(frozen=True, kw_only=True)
class FilterExpressionVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/FilterExpression/oneOf/1"
    kind: Literal["all", "any"] = dc_field(repr=True, metadata={"wire": "kind"})
    filters: list[FilterExpression] = dc_field(repr=True, metadata={"wire": "filters"})


@dataclass(frozen=True, kw_only=True)
class FilterExpressionVariant3(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/FilterExpression/oneOf/2"
    kind: Literal["not"] = dc_field(repr=True, metadata={"wire": "kind"})
    filter: FilterExpression = dc_field(repr=True, metadata={"wire": "filter"})


@dataclass(frozen=True, kw_only=True)
class SearchRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SearchRequest"
    kinds: list[EntityKind] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "kinds"}
    )
    query: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "query"})
    filter: FilterExpression | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "filter"}
    )
    sort: list[SearchRequestSortItem] | UnsetType = dc_field(
        default=UNSET, repr=True, metadata={"wire": "sort"}
    )
    limit: int | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "limit"})
    cursor: str | UnsetType = dc_field(default=UNSET, repr=True, metadata={"wire": "cursor"})


@dataclass(frozen=True, kw_only=True)
class SearchRequestSortItem(Model):
    _schema_ref: ClassVar[str] = (
        "openapi.json#/components/schemas/SearchRequest/properties/sort/items"
    )
    field: str = dc_field(repr=True, metadata={"wire": "field"})
    direction: Literal["asc", "desc"] = dc_field(repr=True, metadata={"wire": "direction"})


@dataclass(frozen=True, kw_only=True)
class SchemaCatalogEntry(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaCatalogEntry"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    provider: str = dc_field(repr=True, metadata={"wire": "provider"})
    package_id: str = dc_field(repr=True, metadata={"wire": "package_id"})
    generation: str = dc_field(repr=True, metadata={"wire": "generation"})
    version: str = dc_field(repr=True, metadata={"wire": "version"})
    source_repository: str = dc_field(repr=True, metadata={"wire": "source_repository"})
    source_revision: str = dc_field(repr=True, metadata={"wire": "source_revision"})
    content_digest: str = dc_field(repr=True, metadata={"wire": "content_digest"})
    authority_ids: list[Id] = dc_field(repr=True, metadata={"wire": "authority_ids"})
    approval_basis: Literal["upstream_release", "verified_maintainer_review"] = dc_field(
        repr=True, metadata={"wire": "approval_basis"}
    )
    availability: Literal["available", "active", "blocked", "withdrawn"] = dc_field(
        repr=True, metadata={"wire": "availability"}
    )
    required_capabilities: list[str] = dc_field(
        repr=True, metadata={"wire": "required_capabilities"}
    )
    proposal_id: str | None = dc_field(repr=True, metadata={"wire": "proposal_id"})


@dataclass(frozen=True, kw_only=True)
class SchemaCatalogPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaCatalogPage"
    items: list[SchemaCatalogEntry] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class ProcessTypeRef(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessTypeRef"
    schema_release_id: Id = dc_field(repr=True, metadata={"wire": "schema_release_id"})
    kind: Literal["collections", "objects", "datasets"] = dc_field(
        repr=True, metadata={"wire": "kind"}
    )
    type_code: str = dc_field(repr=True, metadata={"wire": "type_code"})


@dataclass(frozen=True, kw_only=True)
class ProcessPropertyRef(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessPropertyRef"
    type: ProcessTypeRef = dc_field(repr=True, metadata={"wire": "type"})
    property_code: str = dc_field(repr=True, metadata={"wire": "property_code"})


@dataclass(frozen=True, kw_only=True)
class ProcessStep(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessStep"
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    title: str = dc_field(repr=True, metadata={"wire": "title"})
    instructions: str = dc_field(repr=True, metadata={"wire": "instructions"})
    responsible_roles: list[str] = dc_field(repr=True, metadata={"wire": "responsible_roles"})
    inputs: list[ProcessTypeRef] = dc_field(repr=True, metadata={"wire": "inputs"})
    outputs: list[ProcessTypeRef] = dc_field(repr=True, metadata={"wire": "outputs"})
    required_properties: list[ProcessPropertyRef] = dc_field(
        repr=True, metadata={"wire": "required_properties"}
    )
    depends_on: list[Id] = dc_field(repr=True, metadata={"wire": "depends_on"})


@dataclass(frozen=True, kw_only=True)
class ProcessDraftRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessDraftRequest"
    name: str = dc_field(repr=True, metadata={"wire": "name"})
    purpose: str = dc_field(repr=True, metadata={"wire": "purpose"})
    workspace: EntityRef = dc_field(repr=True, metadata={"wire": "workspace"})
    schema_release_ids: list[Id] = dc_field(repr=True, metadata={"wire": "schema_release_ids"})
    proposal_ids: list[Id] = dc_field(repr=True, metadata={"wire": "proposal_ids"})
    steps: list[ProcessStep] = dc_field(repr=True, metadata={"wire": "steps"})


@dataclass(frozen=True, kw_only=True)
class ProcessDefinition(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessDefinition"
    name: str = dc_field(repr=True, metadata={"wire": "name"})
    purpose: str = dc_field(repr=True, metadata={"wire": "purpose"})
    workspace: EntityRef = dc_field(repr=True, metadata={"wire": "workspace"})
    schema_release_ids: list[Id] = dc_field(repr=True, metadata={"wire": "schema_release_ids"})
    proposal_ids: list[Id] = dc_field(repr=True, metadata={"wire": "proposal_ids"})
    steps: list[ProcessStep] = dc_field(repr=True, metadata={"wire": "steps"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    state: Literal["draft", "published"] = dc_field(repr=True, metadata={"wire": "state"})
    published_revision: str | None = dc_field(repr=True, metadata={"wire": "published_revision"})
    author_id: Id = dc_field(repr=True, metadata={"wire": "author_id"})
    updated_at: Timestamp = dc_field(repr=True, metadata={"wire": "updated_at"})


@dataclass(frozen=True, kw_only=True)
class ProcessPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessPage"
    items: list[ProcessDefinition] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class PublishProcessRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/PublishProcessRequest"
    expected_draft_revision: Revision = dc_field(
        repr=True, metadata={"wire": "expected_draft_revision"}
    )


@dataclass(frozen=True, kw_only=True)
class SchemaProposalDraftRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaProposalDraftRequest"
    title: str = dc_field(repr=True, metadata={"wire": "title"})
    rationale: str = dc_field(repr=True, metadata={"wire": "rationale"})
    base_schema_release_ids: list[Id] = dc_field(
        repr=True, metadata={"wire": "base_schema_release_ids"}
    )
    candidate_bundle: ModelBundle = dc_field(repr=True, metadata={"wire": "candidate_bundle"})


@dataclass(frozen=True, kw_only=True)
class SchemaReviewEvidence(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaReviewEvidence"
    authority_id: Id = dc_field(repr=True, metadata={"wire": "authority_id"})
    source_repository: str = dc_field(repr=True, metadata={"wire": "source_repository"})
    reviewer_id: str = dc_field(repr=True, metadata={"wire": "reviewer_id"})
    decision: Literal["approved", "changes_requested", "rejected", "pending"] = dc_field(
        repr=True, metadata={"wire": "decision"}
    )
    candidate_revision: Revision = dc_field(repr=True, metadata={"wire": "candidate_revision"})
    candidate_digest: str = dc_field(repr=True, metadata={"wire": "candidate_digest"})
    base_schema_release_ids: list[Id] = dc_field(
        repr=True, metadata={"wire": "base_schema_release_ids"}
    )
    evidence_uri: str = dc_field(repr=True, metadata={"wire": "evidence_uri"})
    verification_state: Literal["verified", "unverified", "unavailable"] = dc_field(
        repr=True, metadata={"wire": "verification_state"}
    )
    verified_at: Timestamp | None = dc_field(repr=True, metadata={"wire": "verified_at"})
    policy_revision: Revision = dc_field(repr=True, metadata={"wire": "policy_revision"})


@dataclass(frozen=True, kw_only=True)
class SchemaProposal(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaProposal"
    title: str = dc_field(repr=True, metadata={"wire": "title"})
    rationale: str = dc_field(repr=True, metadata={"wire": "rationale"})
    base_schema_release_ids: list[Id] = dc_field(
        repr=True, metadata={"wire": "base_schema_release_ids"}
    )
    candidate_bundle: ModelBundle = dc_field(repr=True, metadata={"wire": "candidate_bundle"})
    id: Id = dc_field(repr=True, metadata={"wire": "id"})
    revision: Revision = dc_field(repr=True, metadata={"wire": "revision"})
    candidate_revision: Revision = dc_field(repr=True, metadata={"wire": "candidate_revision"})
    candidate_digest: str = dc_field(repr=True, metadata={"wire": "candidate_digest"})
    proposer_id: Id = dc_field(repr=True, metadata={"wire": "proposer_id"})
    authority_ids: list[Id] = dc_field(repr=True, metadata={"wire": "authority_ids"})
    state: Literal[
        "draft", "in_review", "changes_requested", "rejected", "approved", "superseded"
    ] = dc_field(repr=True, metadata={"wire": "state"})
    review_evidence: list[SchemaReviewEvidence] = dc_field(
        repr=True, metadata={"wire": "review_evidence"}
    )


@dataclass(frozen=True, kw_only=True)
class SchemaProposalPage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaProposalPage"
    items: list[SchemaProposal] = dc_field(repr=True, metadata={"wire": "items"})
    page: PageInfo = dc_field(repr=True, metadata={"wire": "page"})


@dataclass(frozen=True, kw_only=True)
class SchemaReviewPackage(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaReviewPackage"
    proposal: SchemaProposal = dc_field(repr=True, metadata={"wire": "proposal"})
    diff: list[ModelChange] = dc_field(repr=True, metadata={"wire": "diff"})
    source_submission_instructions: list[str] = dc_field(
        repr=True, metadata={"wire": "source_submission_instructions"}
    )
    contribution_artifact: ModelBundle = dc_field(
        repr=True, metadata={"wire": "contribution_artifact"}
    )


@dataclass(frozen=True, kw_only=True)
class CheckSchemaReviewRequest(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CheckSchemaReviewRequest"
    candidate_revision: Revision = dc_field(repr=True, metadata={"wire": "candidate_revision"})
    evidence_uris: list[str] = dc_field(repr=True, metadata={"wire": "evidence_uris"})


@dataclass(frozen=True, kw_only=True)
class ApprovedSchemaSourceVariant1(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ApprovedSchemaSource/oneOf/0"
    kind: Literal["catalog_release"] = dc_field(repr=True, metadata={"wire": "kind"})
    schema_release_id: Id = dc_field(repr=True, metadata={"wire": "schema_release_id"})


@dataclass(frozen=True, kw_only=True)
class ApprovedSchemaSourceVariant2(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ApprovedSchemaSource/oneOf/1"
    kind: Literal["approved_proposal"] = dc_field(repr=True, metadata={"wire": "kind"})
    proposal_id: Id = dc_field(repr=True, metadata={"wire": "proposal_id"})
    candidate_revision: Revision = dc_field(repr=True, metadata={"wire": "candidate_revision"})


@dataclass(frozen=True, kw_only=True)
class SchemaCatalogRelease(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/SchemaCatalogRelease"
    entry: SchemaCatalogEntry = dc_field(repr=True, metadata={"wire": "entry"})
    bundle: ModelBundle = dc_field(repr=True, metadata={"wire": "bundle"})


@dataclass(frozen=True, kw_only=True)
class DatasetStorageView(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/DatasetStorageView"
    availability: Literal["available", "unavailable", "external", "archived", "container"] = (
        dc_field(repr=True, metadata={"wire": "availability"})
    )
    index_available: bool = dc_field(repr=True, metadata={"wire": "index_available"})
    native_metadata: JsonText = dc_field(repr=True, metadata={"wire": "native_metadata"})


@dataclass(frozen=True, kw_only=True)
class CompatibilityProfileSummary(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/CompatibilityProfileSummary"
    id: str = dc_field(repr=True, metadata={"wire": "id"})
    label: str = dc_field(repr=True, metadata={"wire": "label"})


@dataclass(frozen=True, kw_only=True)
class ProcessSubmissionContext(Model):
    _schema_ref: ClassVar[str] = "openapi.json#/components/schemas/ProcessSubmissionContext"
    process_id: Id = dc_field(repr=True, metadata={"wire": "process_id"})
    process_revision: Revision = dc_field(repr=True, metadata={"wire": "process_revision"})
    node_id: Id = dc_field(repr=True, metadata={"wire": "node_id"})
    binding_role: Literal["input", "output"] = dc_field(
        repr=True, metadata={"wire": "binding_role"}
    )
    binding: ProcessTypeRef = dc_field(repr=True, metadata={"wire": "binding"})


@dataclass(frozen=True, kw_only=True)
class BundleDigest(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Digest"
    algorithm: Literal["sha256"] = dc_field(repr=True, metadata={"wire": "algorithm"})
    value: str = dc_field(repr=True, metadata={"wire": "value"})


@dataclass(frozen=True, kw_only=True)
class BundleLocalizedText(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/LocalizedText"
    default: str = dc_field(repr=True, metadata={"wire": "default"})
    translations: dict[str, str] = dc_field(repr=True, metadata={"wire": "translations"})


@dataclass(frozen=True, kw_only=True)
class BundleLocalizedLabel(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/LocalizedLabel"
    default: str = dc_field(repr=True, metadata={"wire": "default"})
    translations: dict[str, str] = dc_field(repr=True, metadata={"wire": "translations"})


@dataclass(frozen=True, kw_only=True)
class BundleSourceLocation(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/SourceLocation"
    path: BundleRelativePath = dc_field(repr=True, metadata={"wire": "path"})
    symbol: str = dc_field(repr=True, metadata={"wire": "symbol"})
    line: int | None = dc_field(repr=True, metadata={"wire": "line"})


@dataclass(frozen=True, kw_only=True)
class BundleDefinitionRef(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/DefinitionRef"
    namespace: BundleNamespace = dc_field(repr=True, metadata={"wire": "namespace"})
    code: BundleCode = dc_field(repr=True, metadata={"wire": "code"})


@dataclass(frozen=True, kw_only=True)
class BundleEntityTypeRef(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/EntityTypeRef"
    namespace: BundleNamespace = dc_field(repr=True, metadata={"wire": "namespace"})
    code: BundleCode = dc_field(repr=True, metadata={"wire": "code"})
    kind: Literal["object", "collection", "dataset"] = dc_field(
        repr=True, metadata={"wire": "kind"}
    )


@dataclass(frozen=True, kw_only=True)
class BundleRawMetadata(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/RawMetadata"
    namespace: BundleNamespace = dc_field(repr=True, metadata={"wire": "namespace"})
    key: BundleIdentifier = dc_field(repr=True, metadata={"wire": "key"})
    value: BundleJsonValue = dc_field(repr=True, metadata={"wire": "value"})
    required: Literal[False] = dc_field(repr=True, metadata={"wire": "required"})
    source: BundleSourceLocation | None = dc_field(repr=True, metadata={"wire": "source"})


@dataclass(frozen=True, kw_only=True)
class BundlePackage(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Package"
    id: BundleIdentifier = dc_field(repr=True, metadata={"wire": "id"})
    name: str = dc_field(repr=True, metadata={"wire": "name"})
    version: str = dc_field(repr=True, metadata={"wire": "version"})
    generation: str = dc_field(repr=True, metadata={"wire": "generation"})
    description: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "description"})


@dataclass(frozen=True, kw_only=True)
class BundleProvenance(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Provenance"
    sourceUri: str = dc_field(repr=True, metadata={"wire": "sourceUri"})
    sourceRelease: str = dc_field(repr=True, metadata={"wire": "sourceRelease"})
    sourceCommit: BundleCommit | None = dc_field(repr=True, metadata={"wire": "sourceCommit"})
    catalogPath: BundleRelativePath = dc_field(repr=True, metadata={"wire": "catalogPath"})
    preparedAt: str = dc_field(repr=True, metadata={"wire": "preparedAt"})
    adapter: BundleProvenanceAdapter = dc_field(repr=True, metadata={"wire": "adapter"})
    licenses: list[BundleProvenanceLicensesItem] = dc_field(
        repr=True, metadata={"wire": "licenses"}
    )
    sourceArchiveDigest: BundleDigest | None = dc_field(
        repr=True, metadata={"wire": "sourceArchiveDigest"}
    )


@dataclass(frozen=True, kw_only=True)
class BundleProvenanceAdapter(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Provenance/properties/adapter"
    name: str = dc_field(repr=True, metadata={"wire": "name"})
    version: str = dc_field(repr=True, metadata={"wire": "version"})


@dataclass(frozen=True, kw_only=True)
class BundleProvenanceLicensesItem(Model):
    _schema_ref: ClassVar[str] = (
        "model-bundle.schema.json#/$defs/Provenance/properties/licenses/items"
    )
    expression: str = dc_field(repr=True, metadata={"wire": "expression"})
    notice: str = dc_field(repr=True, metadata={"wire": "notice"})


@dataclass(frozen=True, kw_only=True)
class BundleDependency(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Dependency"
    packageId: BundleIdentifier = dc_field(repr=True, metadata={"wire": "packageId"})
    version: str = dc_field(repr=True, metadata={"wire": "version"})
    generation: str = dc_field(repr=True, metadata={"wire": "generation"})
    sourceCommit: BundleCommit | None = dc_field(repr=True, metadata={"wire": "sourceCommit"})
    bundleDigest: BundleDigest | None = dc_field(repr=True, metadata={"wire": "bundleDigest"})


@dataclass(frozen=True, kw_only=True)
class BundleSourceCounts(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/SourceCounts"
    objectDefinitions: int = dc_field(repr=True, metadata={"wire": "objectDefinitions"})
    collectionDefinitions: int = dc_field(repr=True, metadata={"wire": "collectionDefinitions"})
    datasetDefinitions: int = dc_field(repr=True, metadata={"wire": "datasetDefinitions"})
    vocabularyDefinitions: int = dc_field(repr=True, metadata={"wire": "vocabularyDefinitions"})
    declaredPropertyAssignments: int = dc_field(
        repr=True, metadata={"wire": "declaredPropertyAssignments"}
    )
    vocabularyTerms: int = dc_field(repr=True, metadata={"wire": "vocabularyTerms"})


@dataclass(frozen=True, kw_only=True)
class BundleNormalizedCounts(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/NormalizedCounts"
    entityTypes: int = dc_field(repr=True, metadata={"wire": "entityTypes"})
    propertyDefinitions: int = dc_field(repr=True, metadata={"wire": "propertyDefinitions"})
    propertyAssignments: int = dc_field(repr=True, metadata={"wire": "propertyAssignments"})
    vocabularies: int = dc_field(repr=True, metadata={"wire": "vocabularies"})
    vocabularyTerms: int = dc_field(repr=True, metadata={"wire": "vocabularyTerms"})
    behaviorReferences: int = dc_field(repr=True, metadata={"wire": "behaviorReferences"})


@dataclass(frozen=True, kw_only=True)
class BundleInventoryMapping(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/InventoryMapping"
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    sourceKind: Literal[
        "entity_type", "property_assignment", "vocabulary", "vocabulary_term", "behavior_reference"
    ] = dc_field(repr=True, metadata={"wire": "sourceKind"})
    normalizedPointers: list[str] = dc_field(repr=True, metadata={"wire": "normalizedPointers"})


@dataclass(frozen=True, kw_only=True)
class BundleInventory(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Inventory"
    method: Literal[
        "independent-source-and-runtime",
        "independent-declarative-source",
        "proposed-declarative-source",
    ] = dc_field(repr=True, metadata={"wire": "method"})
    sourceCounts: BundleSourceCounts = dc_field(repr=True, metadata={"wire": "sourceCounts"})
    normalizedCounts: BundleNormalizedCounts = dc_field(
        repr=True, metadata={"wire": "normalizedCounts"}
    )
    sourceFiles: list[BundleRelativePath] = dc_field(repr=True, metadata={"wire": "sourceFiles"})
    mappings: list[BundleInventoryMapping] = dc_field(repr=True, metadata={"wire": "mappings"})
    skippedDefinitions: list[JsonValue] = dc_field(
        repr=True, metadata={"wire": "skippedDefinitions"}
    )
    unrecognizedRequiredSemantics: list[JsonValue] = dc_field(
        repr=True, metadata={"wire": "unrecognizedRequiredSemantics"}
    )


@dataclass(frozen=True, kw_only=True)
class BundleNativeConstraint(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/NativeConstraint"
    nativeValue: str | bool | None = dc_field(repr=True, metadata={"wire": "nativeValue"})
    requiredCapability: BundleCapability | None = dc_field(
        repr=True, metadata={"wire": "requiredCapability"}
    )


@dataclass(frozen=True, kw_only=True)
class BundleMultiplicity(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Multiplicity"
    mode: Literal["single", "multiple"] = dc_field(repr=True, metadata={"wire": "mode"})
    minItems: int | None = dc_field(repr=True, metadata={"wire": "minItems"})
    maxItems: int | None = dc_field(repr=True, metadata={"wire": "maxItems"})
    uniqueItems: bool = dc_field(repr=True, metadata={"wire": "uniqueItems"})
    itemNullable: bool = dc_field(repr=True, metadata={"wire": "itemNullable"})


@dataclass(frozen=True, kw_only=True)
class BundleUnits(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Units"
    symbol: str = dc_field(repr=True, metadata={"wire": "symbol"})
    sourceSyntax: str = dc_field(repr=True, metadata={"wire": "sourceSyntax"})
    labelIncludesUnits: bool = dc_field(repr=True, metadata={"wire": "labelIncludesUnits"})
    valueConversion: Literal["none"] = dc_field(repr=True, metadata={"wire": "valueConversion"})


@dataclass(frozen=True, kw_only=True)
class BundleAncestry(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Ancestry"
    declaredParents: list[BundleEntityTypeRef] = dc_field(
        repr=True, metadata={"wire": "declaredParents"}
    )
    linearization: list[BundleEntityTypeRef] = dc_field(
        repr=True, metadata={"wire": "linearization"}
    )
    declaredAssignments: list[BundleIdentifier] = dc_field(
        repr=True, metadata={"wire": "declaredAssignments"}
    )
    effectiveAssignments: list[BundleIdentifier] = dc_field(
        repr=True, metadata={"wire": "effectiveAssignments"}
    )


@dataclass(frozen=True, kw_only=True)
class BundleEntityType(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/EntityType"
    ref: BundleEntityTypeRef = dc_field(repr=True, metadata={"wire": "ref"})
    description: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "description"})
    previousVersions: list[str] = dc_field(repr=True, metadata={"wire": "previousVersions"})
    ontologyIris: list[str] = dc_field(repr=True, metadata={"wire": "ontologyIris"})
    ancestry: BundleAncestry = dc_field(repr=True, metadata={"wire": "ancestry"})
    generatedCode: BundleEntityTypeGeneratedCodeVariant1 | None = dc_field(
        repr=True, metadata={"wire": "generatedCode"}
    )
    validationBehavior: BundleDefinitionRef | None = dc_field(
        repr=True, metadata={"wire": "validationBehavior"}
    )
    datasetPresentation: BundleEntityTypeDatasetPresentationVariant1 | None = dc_field(
        repr=True, metadata={"wire": "datasetPresentation"}
    )
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class BundleEntityTypeGeneratedCodeVariant1(Model):
    _schema_ref: ClassVar[str] = (
        "model-bundle.schema.json#/$defs/EntityType/properties/generatedCode/anyOf/0"
    )
    autoGenerate: bool = dc_field(repr=True, metadata={"wire": "autoGenerate"})
    prefix: str | None = dc_field(repr=True, metadata={"wire": "prefix"})
    behavior: BundleDefinitionRef | None = dc_field(repr=True, metadata={"wire": "behavior"})


@dataclass(frozen=True, kw_only=True)
class BundleEntityTypeDatasetPresentationVariant1(Model):
    _schema_ref: ClassVar[str] = (
        "model-bundle.schema.json#/$defs/EntityType/properties/datasetPresentation/anyOf/0"
    )
    mainFilePattern: str | None = dc_field(repr=True, metadata={"wire": "mainFilePattern"})
    mainFilePath: str | None = dc_field(repr=True, metadata={"wire": "mainFilePath"})


@dataclass(frozen=True, kw_only=True)
class BundlePropertyDefinition(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/PropertyDefinition"
    ref: BundleDefinitionRef = dc_field(repr=True, metadata={"wire": "ref"})
    label: BundleLocalizedLabel = dc_field(repr=True, metadata={"wire": "label"})
    description: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "description"})
    dataType: Literal[
        "BOOLEAN",
        "CONTROLLEDVOCABULARY",
        "DATE",
        "HYPERLINK",
        "INTEGER",
        "MULTILINE_VARCHAR",
        "OBJECT",
        "SAMPLE",
        "REAL",
        "TIMESTAMP",
        "VARCHAR",
        "XML",
        "JSON",
    ] = dc_field(repr=True, metadata={"wire": "dataType"})
    multiplicity: BundleMultiplicity = dc_field(repr=True, metadata={"wire": "multiplicity"})
    units: BundleUnits | None = dc_field(repr=True, metadata={"wire": "units"})
    vocabulary: BundleDefinitionRef | None = dc_field(repr=True, metadata={"wire": "vocabulary"})
    referenceTarget: BundleEntityTypeRef | None = dc_field(
        repr=True, metadata={"wire": "referenceTarget"}
    )
    dynamicBehavior: BundleDefinitionRef | None = dc_field(
        repr=True, metadata={"wire": "dynamicBehavior"}
    )
    previousVersions: list[str] = dc_field(repr=True, metadata={"wire": "previousVersions"})
    ontologyIris: list[str] = dc_field(repr=True, metadata={"wire": "ontologyIris"})
    widget: Literal["default", "word_processor", "spreadsheet"] = dc_field(
        repr=True, metadata={"wire": "widget"}
    )
    nativeMetadata: list[BundleRawMetadata] = dc_field(
        repr=True, metadata={"wire": "nativeMetadata"}
    )
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class BundlePropertyAssignment(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/PropertyAssignment"
    id: BundleIdentifier = dc_field(repr=True, metadata={"wire": "id"})
    ownerType: BundleEntityTypeRef = dc_field(repr=True, metadata={"wire": "ownerType"})
    property: BundleDefinitionRef = dc_field(repr=True, metadata={"wire": "property"})
    origin: Literal["declared", "inherited", "override"] = dc_field(
        repr=True, metadata={"wire": "origin"}
    )
    declaredIn: BundleEntityTypeRef = dc_field(repr=True, metadata={"wire": "declaredIn"})
    sourceAssignment: BundleIdentifier | None = dc_field(
        repr=True, metadata={"wire": "sourceAssignment"}
    )
    overrides: list[BundleIdentifier] = dc_field(repr=True, metadata={"wire": "overrides"})
    required: bool = dc_field(repr=True, metadata={"wire": "required"})
    visibleInEdit: bool = dc_field(repr=True, metadata={"wire": "visibleInEdit"})
    section: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "section"})
    ordinal: int | None = dc_field(repr=True, metadata={"wire": "ordinal"})
    uniqueness: BundleNativeConstraint = dc_field(repr=True, metadata={"wire": "uniqueness"})
    internalAssignment: BundleNativeConstraint = dc_field(
        repr=True, metadata={"wire": "internalAssignment"}
    )
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class BundleVocabulary(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/Vocabulary"
    ref: BundleDefinitionRef = dc_field(repr=True, metadata={"wire": "ref"})
    description: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "description"})
    urlTemplate: str | None = dc_field(repr=True, metadata={"wire": "urlTemplate"})
    previousVersions: list[str] = dc_field(repr=True, metadata={"wire": "previousVersions"})
    ontologyIris: list[str] = dc_field(repr=True, metadata={"wire": "ontologyIris"})
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class BundleVocabularyTerm(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/VocabularyTerm"
    vocabulary: BundleDefinitionRef = dc_field(repr=True, metadata={"wire": "vocabulary"})
    code: BundleCode = dc_field(repr=True, metadata={"wire": "code"})
    label: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "label"})
    description: BundleLocalizedText = dc_field(repr=True, metadata={"wire": "description"})
    official: bool = dc_field(repr=True, metadata={"wire": "official"})
    ordinal: int | None = dc_field(repr=True, metadata={"wire": "ordinal"})
    previousVersions: list[str] = dc_field(repr=True, metadata={"wire": "previousVersions"})
    ontologyIris: list[str] = dc_field(repr=True, metadata={"wire": "ontologyIris"})
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


@dataclass(frozen=True, kw_only=True)
class BundleBehaviorReference(Model):
    _schema_ref: ClassVar[str] = "model-bundle.schema.json#/$defs/BehaviorReference"
    ref: BundleDefinitionRef = dc_field(repr=True, metadata={"wire": "ref"})
    kind: Literal["entity_validation", "property_dynamic", "code_generation"] = dc_field(
        repr=True, metadata={"wire": "kind"}
    )
    sourceReference: str = dc_field(repr=True, metadata={"wire": "sourceReference"})
    sourceCodeDigest: BundleDigest | None = dc_field(
        repr=True, metadata={"wire": "sourceCodeDigest"}
    )
    requiredCapability: BundleCapability = dc_field(
        repr=True, metadata={"wire": "requiredCapability"}
    )
    source: BundleSourceLocation = dc_field(repr=True, metadata={"wire": "source"})
    rawMetadata: list[BundleRawMetadata] = dc_field(repr=True, metadata={"wire": "rawMetadata"})


Id: TypeAlias = str
Revision: TypeAlias = str
IntegerString: TypeAlias = str
UnsignedString: TypeAlias = str
DecimalString: TypeAlias = str
Timestamp: TypeAlias = str
JsonText: TypeAlias = str
EntityKind: TypeAlias = Literal["spaces", "projects", "collections", "objects", "datasets"]
ScalarValue: TypeAlias = Union[
    "ScalarValueVariant1",
    "ScalarValueVariant2",
    "ScalarValueVariant3",
    "ScalarValueVariant4",
    "ScalarValueVariant5",
    "ScalarValueVariant6",
    "ScalarValueVariant7",
    "ScalarValueVariant8",
    "ScalarValueVariant9",
    "ScalarValueVariant10",
    "ScalarValueVariant11",
    "ScalarValueVariant12",
]
PropertyValue: TypeAlias = Union["ScalarValue", "PropertyValueVariant2"]
Properties: TypeAlias = dict[str, Union["PropertyValue", None]]
RelationKind: TypeAlias = Literal["semantic_reference", "parent_child"]
AccessScope: TypeAlias = Union["AccessScopeVariant1", "AccessScopeVariant2"]
SessionInitiation: TypeAlias = Union["Session", "LoginChallenge"]
TransferTarget: TypeAlias = Union[
    "TransferTargetVariant1", "TransferTargetVariant2", "TransferTargetVariant3"
]
OperationState: TypeAlias = Literal[
    "queued",
    "accepted",
    "preparing",
    "prepared",
    "commit_decided",
    "committing",
    "completed",
    "abort_decided",
    "aborting",
    "failed",
    "cancelled",
    "recovering",
]
OperationResult: TypeAlias = Union[
    "OperationResultVariant1",
    "OperationResultVariant2",
    "OperationResultVariant3",
    "OperationResultVariant4",
    "OperationResultVariant5",
    "OperationResultVariant6",
    "OperationResultVariant7",
    "OperationResultVariant8",
    "OperationResultVariant9",
    "OperationResultVariant10",
    "OperationResultVariant11",
    "OperationResultVariant12",
    "OperationResultVariant13",
    "OperationResultVariant14",
    "OperationResultVariant15",
    "OperationResultVariant16",
    "OperationResultVariant17",
]
FilterExpression: TypeAlias = Union[
    "TypedFilter", "FilterExpressionVariant2", "FilterExpressionVariant3"
]
ApprovedSchemaSource: TypeAlias = Union[
    "ApprovedSchemaSourceVariant1", "ApprovedSchemaSourceVariant2"
]
RealString: TypeAlias = str
BundleIdentifier: TypeAlias = str
BundleNamespace: TypeAlias = str
BundleCode: TypeAlias = str
BundleRelativePath: TypeAlias = str
BundleCapability: TypeAlias = str
BundleCommit: TypeAlias = str
BundleJsonValue: TypeAlias = (
    None | bool | Decimal | str | list["BundleJsonValue"] | dict[str, "BundleJsonValue"]
)

MODEL_TYPES: dict[str, type[Model]] = {
    "model-bundle.schema.json#": ModelBundle,
    "model-bundle.schema.json#/properties/definitions": ModelBundleDefinitions,
    "openapi.json#/components/schemas/EntityRef": EntityRef,
    "openapi.json#/components/schemas/Placement": Placement,
    "openapi.json#/components/schemas/ScalarValue/oneOf/0": ScalarValueVariant1,
    "openapi.json#/components/schemas/ScalarValue/oneOf/1": ScalarValueVariant2,
    "openapi.json#/components/schemas/ScalarValue/oneOf/2": ScalarValueVariant3,
    "openapi.json#/components/schemas/ScalarValue/oneOf/3": ScalarValueVariant4,
    "openapi.json#/components/schemas/ScalarValue/oneOf/4": ScalarValueVariant5,
    "openapi.json#/components/schemas/ScalarValue/oneOf/5": ScalarValueVariant6,
    "openapi.json#/components/schemas/ScalarValue/oneOf/6": ScalarValueVariant7,
    "openapi.json#/components/schemas/ScalarValue/oneOf/7": ScalarValueVariant8,
    "openapi.json#/components/schemas/ScalarValue/oneOf/8": ScalarValueVariant9,
    "openapi.json#/components/schemas/ScalarValue/oneOf/9": ScalarValueVariant10,
    "openapi.json#/components/schemas/ScalarValue/oneOf/10": ScalarValueVariant11,
    "openapi.json#/components/schemas/ScalarValue/oneOf/10/properties/value": ScalarValueVariant11Value,
    "openapi.json#/components/schemas/ScalarValue/oneOf/11": ScalarValueVariant12,
    "openapi.json#/components/schemas/PropertyValue/oneOf/1": PropertyValueVariant2,
    "openapi.json#/components/schemas/Attribution": Attribution,
    "openapi.json#/components/schemas/Entity": Entity,
    "openapi.json#/components/schemas/CreateEntityRequest": CreateEntityRequest,
    "openapi.json#/components/schemas/UpdateEntityRequest": UpdateEntityRequest,
    "openapi.json#/components/schemas/RestoreEntityRequest": RestoreEntityRequest,
    "openapi.json#/components/schemas/LifecycleRequest": LifecycleRequest,
    "openapi.json#/components/schemas/Relation": Relation,
    "openapi.json#/components/schemas/CreateRelationRequest": CreateRelationRequest,
    "openapi.json#/components/schemas/HistoryEntry": HistoryEntry,
    "openapi.json#/components/schemas/HistoryEntry/properties/changes/items": HistoryEntryChangesItem,
    "openapi.json#/components/schemas/FieldError": FieldError,
    "openapi.json#/components/schemas/Problem": Problem,
    "openapi.json#/components/schemas/PageInfo": PageInfo,
    "openapi.json#/components/schemas/EntityPage": EntityPage,
    "openapi.json#/components/schemas/RelationPage": RelationPage,
    "openapi.json#/components/schemas/HistoryPage": HistoryPage,
    "openapi.json#/components/schemas/PropertyDefinition": PropertyDefinition,
    "openapi.json#/components/schemas/PropertyAssignment": PropertyAssignment,
    "openapi.json#/components/schemas/EntityType": EntityType,
    "openapi.json#/components/schemas/Vocabulary": Vocabulary,
    "openapi.json#/components/schemas/VocabularyTerm": VocabularyTerm,
    "openapi.json#/components/schemas/TypePage": TypePage,
    "openapi.json#/components/schemas/PropertyDefinitionPage": PropertyDefinitionPage,
    "openapi.json#/components/schemas/VocabularyPage": VocabularyPage,
    "openapi.json#/components/schemas/VocabularyTermPage": VocabularyTermPage,
    "openapi.json#/components/schemas/InstalledModel": InstalledModel,
    "openapi.json#/components/schemas/ModelChange": ModelChange,
    "openapi.json#/components/schemas/ModelPreview": ModelPreview,
    "openapi.json#/components/schemas/PreviewModelRequest": PreviewModelRequest,
    "openapi.json#/components/schemas/ApplyModelPreviewRequest": ApplyModelPreviewRequest,
    "openapi.json#/components/schemas/ModelApplication": ModelApplication,
    "openapi.json#/components/schemas/ModelPage": ModelPage,
    "openapi.json#/components/schemas/ModelApplicationPage": ModelApplicationPage,
    "openapi.json#/components/schemas/Identity": Identity,
    "openapi.json#/components/schemas/CreateIdentityRequest": CreateIdentityRequest,
    "openapi.json#/components/schemas/UpdateIdentityRequest": UpdateIdentityRequest,
    "openapi.json#/components/schemas/Group": Group,
    "openapi.json#/components/schemas/GroupRequest": GroupRequest,
    "openapi.json#/components/schemas/GroupPatch": GroupPatch,
    "openapi.json#/components/schemas/Membership": Membership,
    "openapi.json#/components/schemas/CreateMembershipRequest": CreateMembershipRequest,
    "openapi.json#/components/schemas/Subject": Subject,
    "openapi.json#/components/schemas/AccessScope/oneOf/0": AccessScopeVariant1,
    "openapi.json#/components/schemas/AccessScope/oneOf/1": AccessScopeVariant2,
    "openapi.json#/components/schemas/Grant": Grant,
    "openapi.json#/components/schemas/CreateGrantRequest": CreateGrantRequest,
    "openapi.json#/components/schemas/RoleDefinition": RoleDefinition,
    "openapi.json#/components/schemas/IdentityPage": IdentityPage,
    "openapi.json#/components/schemas/GroupPage": GroupPage,
    "openapi.json#/components/schemas/MembershipPage": MembershipPage,
    "openapi.json#/components/schemas/GrantPage": GrantPage,
    "openapi.json#/components/schemas/RolePage": RolePage,
    "openapi.json#/components/schemas/AuthProvider": AuthProvider,
    "openapi.json#/components/schemas/AuthProviderList": AuthProviderList,
    "openapi.json#/components/schemas/Session": Session,
    "openapi.json#/components/schemas/LoginChallenge": LoginChallenge,
    "openapi.json#/components/schemas/CreateSessionRequest": CreateSessionRequest,
    "openapi.json#/components/schemas/CompleteSessionRequest": CompleteSessionRequest,
    "openapi.json#/components/schemas/CompatibilityIssue": CompatibilityIssue,
    "openapi.json#/components/schemas/CompatibilityReport": CompatibilityReport,
    "openapi.json#/components/schemas/CompatibilityAssessmentRequest": CompatibilityAssessmentRequest,
    "openapi.json#/components/schemas/Handover": Handover,
    "openapi.json#/components/schemas/CreateHandoverRequest": CreateHandoverRequest,
    "openapi.json#/components/schemas/HandoverEvidence": HandoverEvidence,
    "openapi.json#/components/schemas/UpdateHandoverRequest": UpdateHandoverRequest,
    "openapi.json#/components/schemas/Capabilities": Capabilities,
    "openapi.json#/components/schemas/DatasetFile": DatasetFile,
    "openapi.json#/components/schemas/EntityFile": EntityFile,
    "openapi.json#/components/schemas/CreateDirectoryRequest": CreateDirectoryRequest,
    "openapi.json#/components/schemas/UpdateEntityFileRequest": UpdateEntityFileRequest,
    "openapi.json#/components/schemas/MoveCopyFileRequest": MoveCopyFileRequest,
    "openapi.json#/components/schemas/RestoreFileRequest": RestoreFileRequest,
    "openapi.json#/components/schemas/Snapshot": Snapshot,
    "openapi.json#/components/schemas/CreateSnapshotRequest": CreateSnapshotRequest,
    "openapi.json#/components/schemas/SnapshotEntry": SnapshotEntry,
    "openapi.json#/components/schemas/DatasetFilePage": DatasetFilePage,
    "openapi.json#/components/schemas/EntityFilePage": EntityFilePage,
    "openapi.json#/components/schemas/SnapshotPage": SnapshotPage,
    "openapi.json#/components/schemas/SnapshotEntryPage": SnapshotEntryPage,
    "openapi.json#/components/schemas/TransferTarget/oneOf/0": TransferTargetVariant1,
    "openapi.json#/components/schemas/TransferTarget/oneOf/1": TransferTargetVariant2,
    "openapi.json#/components/schemas/TransferTarget/oneOf/2": TransferTargetVariant3,
    "openapi.json#/components/schemas/TransferFileInput": TransferFileInput,
    "openapi.json#/components/schemas/TransferFile": TransferFile,
    "openapi.json#/components/schemas/CreateTransferRequest": CreateTransferRequest,
    "openapi.json#/components/schemas/Transfer": Transfer,
    "openapi.json#/components/schemas/Transfer/properties/published_resources/items": TransferPublishedResourcesItem,
    "openapi.json#/components/schemas/TransferChunk": TransferChunk,
    "openapi.json#/components/schemas/TransferChunkPage": TransferChunkPage,
    "openapi.json#/components/schemas/FinalizeTransferRequest": FinalizeTransferRequest,
    "openapi.json#/components/schemas/FinalizeTransferRequest/properties/file_checksums/items": FinalizeTransferRequestFileChecksumsItem,
    "openapi.json#/components/schemas/DeletionResult": DeletionResult,
    "openapi.json#/components/schemas/OperationStatusResult": OperationStatusResult,
    "openapi.json#/components/schemas/OperationResult/oneOf/0": OperationResultVariant1,
    "openapi.json#/components/schemas/OperationResult/oneOf/1": OperationResultVariant2,
    "openapi.json#/components/schemas/OperationResult/oneOf/2": OperationResultVariant3,
    "openapi.json#/components/schemas/OperationResult/oneOf/3": OperationResultVariant4,
    "openapi.json#/components/schemas/OperationResult/oneOf/4": OperationResultVariant5,
    "openapi.json#/components/schemas/OperationResult/oneOf/5": OperationResultVariant6,
    "openapi.json#/components/schemas/OperationResult/oneOf/6": OperationResultVariant7,
    "openapi.json#/components/schemas/OperationResult/oneOf/7": OperationResultVariant8,
    "openapi.json#/components/schemas/OperationResult/oneOf/8": OperationResultVariant9,
    "openapi.json#/components/schemas/OperationResult/oneOf/9": OperationResultVariant10,
    "openapi.json#/components/schemas/OperationResult/oneOf/10": OperationResultVariant11,
    "openapi.json#/components/schemas/OperationResult/oneOf/11": OperationResultVariant12,
    "openapi.json#/components/schemas/OperationResult/oneOf/12": OperationResultVariant13,
    "openapi.json#/components/schemas/OperationResult/oneOf/13": OperationResultVariant14,
    "openapi.json#/components/schemas/OperationResult/oneOf/14": OperationResultVariant15,
    "openapi.json#/components/schemas/OperationResult/oneOf/15": OperationResultVariant16,
    "openapi.json#/components/schemas/OperationResult/oneOf/16": OperationResultVariant17,
    "openapi.json#/components/schemas/Operation": Operation,
    "openapi.json#/components/schemas/Operation/properties/progress": OperationProgress,
    "openapi.json#/components/schemas/Operation/properties/result_identity": OperationResultIdentity,
    "openapi.json#/components/schemas/OperationPage": OperationPage,
    "openapi.json#/components/schemas/CancelOperationRequest": CancelOperationRequest,
    "openapi.json#/components/schemas/Health": Health,
    "openapi.json#/components/schemas/TypedFilter": TypedFilter,
    "openapi.json#/components/schemas/FilterExpression/oneOf/1": FilterExpressionVariant2,
    "openapi.json#/components/schemas/FilterExpression/oneOf/2": FilterExpressionVariant3,
    "openapi.json#/components/schemas/SearchRequest": SearchRequest,
    "openapi.json#/components/schemas/SearchRequest/properties/sort/items": SearchRequestSortItem,
    "openapi.json#/components/schemas/SchemaCatalogEntry": SchemaCatalogEntry,
    "openapi.json#/components/schemas/SchemaCatalogPage": SchemaCatalogPage,
    "openapi.json#/components/schemas/ProcessTypeRef": ProcessTypeRef,
    "openapi.json#/components/schemas/ProcessPropertyRef": ProcessPropertyRef,
    "openapi.json#/components/schemas/ProcessStep": ProcessStep,
    "openapi.json#/components/schemas/ProcessDraftRequest": ProcessDraftRequest,
    "openapi.json#/components/schemas/ProcessDefinition": ProcessDefinition,
    "openapi.json#/components/schemas/ProcessPage": ProcessPage,
    "openapi.json#/components/schemas/PublishProcessRequest": PublishProcessRequest,
    "openapi.json#/components/schemas/SchemaProposalDraftRequest": SchemaProposalDraftRequest,
    "openapi.json#/components/schemas/SchemaReviewEvidence": SchemaReviewEvidence,
    "openapi.json#/components/schemas/SchemaProposal": SchemaProposal,
    "openapi.json#/components/schemas/SchemaProposalPage": SchemaProposalPage,
    "openapi.json#/components/schemas/SchemaReviewPackage": SchemaReviewPackage,
    "openapi.json#/components/schemas/CheckSchemaReviewRequest": CheckSchemaReviewRequest,
    "openapi.json#/components/schemas/ApprovedSchemaSource/oneOf/0": ApprovedSchemaSourceVariant1,
    "openapi.json#/components/schemas/ApprovedSchemaSource/oneOf/1": ApprovedSchemaSourceVariant2,
    "openapi.json#/components/schemas/SchemaCatalogRelease": SchemaCatalogRelease,
    "openapi.json#/components/schemas/DatasetStorageView": DatasetStorageView,
    "openapi.json#/components/schemas/CompatibilityProfileSummary": CompatibilityProfileSummary,
    "openapi.json#/components/schemas/ProcessSubmissionContext": ProcessSubmissionContext,
    "model-bundle.schema.json#/$defs/Digest": BundleDigest,
    "model-bundle.schema.json#/$defs/LocalizedText": BundleLocalizedText,
    "model-bundle.schema.json#/$defs/LocalizedLabel": BundleLocalizedLabel,
    "model-bundle.schema.json#/$defs/SourceLocation": BundleSourceLocation,
    "model-bundle.schema.json#/$defs/DefinitionRef": BundleDefinitionRef,
    "model-bundle.schema.json#/$defs/EntityTypeRef": BundleEntityTypeRef,
    "model-bundle.schema.json#/$defs/RawMetadata": BundleRawMetadata,
    "model-bundle.schema.json#/$defs/Package": BundlePackage,
    "model-bundle.schema.json#/$defs/Provenance": BundleProvenance,
    "model-bundle.schema.json#/$defs/Provenance/properties/adapter": BundleProvenanceAdapter,
    "model-bundle.schema.json#/$defs/Provenance/properties/licenses/items": BundleProvenanceLicensesItem,
    "model-bundle.schema.json#/$defs/Dependency": BundleDependency,
    "model-bundle.schema.json#/$defs/SourceCounts": BundleSourceCounts,
    "model-bundle.schema.json#/$defs/NormalizedCounts": BundleNormalizedCounts,
    "model-bundle.schema.json#/$defs/InventoryMapping": BundleInventoryMapping,
    "model-bundle.schema.json#/$defs/Inventory": BundleInventory,
    "model-bundle.schema.json#/$defs/NativeConstraint": BundleNativeConstraint,
    "model-bundle.schema.json#/$defs/Multiplicity": BundleMultiplicity,
    "model-bundle.schema.json#/$defs/Units": BundleUnits,
    "model-bundle.schema.json#/$defs/Ancestry": BundleAncestry,
    "model-bundle.schema.json#/$defs/EntityType": BundleEntityType,
    "model-bundle.schema.json#/$defs/EntityType/properties/generatedCode/anyOf/0": BundleEntityTypeGeneratedCodeVariant1,
    "model-bundle.schema.json#/$defs/EntityType/properties/datasetPresentation/anyOf/0": BundleEntityTypeDatasetPresentationVariant1,
    "model-bundle.schema.json#/$defs/PropertyDefinition": BundlePropertyDefinition,
    "model-bundle.schema.json#/$defs/PropertyAssignment": BundlePropertyAssignment,
    "model-bundle.schema.json#/$defs/Vocabulary": BundleVocabulary,
    "model-bundle.schema.json#/$defs/VocabularyTerm": BundleVocabularyTerm,
    "model-bundle.schema.json#/$defs/BehaviorReference": BundleBehaviorReference,
}
