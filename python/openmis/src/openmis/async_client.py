"""Generated operation methods; shared transport owns HTTP policy."""

from __future__ import annotations

from typing import cast

from . import models as m
from ._async import AsyncTransport
from .streaming import AsyncDownloadStream, AsyncReader, ByteRange, chunk_headers, read_async_upload


class AsyncClient(AsyncTransport):
    async def get_health(self) -> m.Health:
        return cast(m.Health, await self._invoke("get_health", {}, {}, {}, None, None))

    async def get_capabilities(self) -> m.Capabilities:
        return cast(m.Capabilities, await self._invoke("get_capabilities", {}, {}, {}, None, None))

    async def list_auth_providers(self) -> m.AuthProviderList:
        return cast(
            m.AuthProviderList, await self._invoke("list_auth_providers", {}, {}, {}, None, None)
        )

    async def create_session(self, body: m.CreateSessionRequest) -> m.SessionInitiation:
        return cast(
            m.SessionInitiation, await self._invoke("create_session", {}, {}, {}, body, None)
        )

    async def complete_session(self, body: m.CompleteSessionRequest) -> m.SessionInitiation:
        return cast(
            m.SessionInitiation, await self._invoke("complete_session", {}, {}, {}, body, None)
        )

    async def get_session(self) -> m.Session:
        return cast(m.Session, await self._invoke("get_session", {}, {}, {}, None, None))

    async def delete_session(self) -> None:
        await self._invoke("delete_session", {}, {}, {}, None, None)

    async def refresh_session(self) -> m.Session:
        return cast(m.Session, await self._invoke("refresh_session", {}, {}, {}, None, None))

    async def list_entities(
        self,
        kind: m.EntityKind,
        *,
        limit: int | None = None,
        cursor: str | None = None,
        query: str | None = None,
        type_code: str | None = None,
        location: str | None = None,
        sort: str | None = None,
        filters: m.FilterExpression | None = None,
    ) -> m.EntityPage:
        return cast(
            m.EntityPage,
            await self._invoke(
                "list_entities",
                {"kind": kind},
                {
                    "limit": limit,
                    "cursor": cursor,
                    "query": query,
                    "type_code": type_code,
                    "location": location,
                    "sort": sort,
                    "filters": filters,
                },
                {},
                None,
                None,
            ),
        )

    async def create_entity(
        self, kind: m.EntityKind, body: m.CreateEntityRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_entity",
                {"kind": kind},
                {},
                {"Idempotency-Key": idempotency_key},
                body,
                None,
            ),
        )

    async def get_entity(self, kind: m.EntityKind, entity_id: str) -> m.Entity:
        return cast(
            m.Entity,
            await self._invoke(
                "get_entity", {"kind": kind, "entity_id": entity_id}, {}, {}, None, None
            ),
        )

    async def update_entity(
        self,
        kind: m.EntityKind,
        entity_id: str,
        body: m.UpdateEntityRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_entity",
                {"kind": kind, "entity_id": entity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def delete_entity(
        self, kind: m.EntityKind, entity_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_entity",
                {"kind": kind, "entity_id": entity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def restore_entity(
        self,
        kind: m.EntityKind,
        entity_id: str,
        body: m.RestoreEntityRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "restore_entity",
                {"kind": kind, "entity_id": entity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def change_entity_lifecycle(
        self,
        kind: m.EntityKind,
        entity_id: str,
        body: m.LifecycleRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "change_entity_lifecycle",
                {"kind": kind, "entity_id": entity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def list_relations(
        self,
        kind: m.EntityKind,
        entity_id: str,
        *,
        limit: int | None = None,
        cursor: str | None = None,
        direction: str | None = None,
        relation_kind: str | None = None,
    ) -> m.RelationPage:
        return cast(
            m.RelationPage,
            await self._invoke(
                "list_relations",
                {"kind": kind, "entity_id": entity_id},
                {
                    "limit": limit,
                    "cursor": cursor,
                    "direction": direction,
                    "relation_kind": relation_kind,
                },
                {},
                None,
                None,
            ),
        )

    async def create_relation(
        self, body: m.CreateRelationRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_relation", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def delete_relation(
        self, relation_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_relation",
                {"relation_id": relation_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_history(
        self,
        kind: m.EntityKind,
        entity_id: str,
        *,
        limit: int | None = None,
        cursor: str | None = None,
    ) -> m.HistoryPage:
        return cast(
            m.HistoryPage,
            await self._invoke(
                "list_history",
                {"kind": kind, "entity_id": entity_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def list_entity_types(
        self, kind: m.EntityKind, *, limit: int | None = None, cursor: str | None = None
    ) -> m.TypePage:
        return cast(
            m.TypePage,
            await self._invoke(
                "list_entity_types",
                {"kind": kind},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def get_entity_type(self, kind: m.EntityKind, type_code: str) -> m.EntityType:
        return cast(
            m.EntityType,
            await self._invoke(
                "get_entity_type", {"kind": kind, "type_code": type_code}, {}, {}, None, None
            ),
        )

    async def list_property_definitions(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.PropertyDefinitionPage:
        return cast(
            m.PropertyDefinitionPage,
            await self._invoke(
                "list_property_definitions", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def get_property_definition(self, property_code: str) -> m.PropertyDefinition:
        return cast(
            m.PropertyDefinition,
            await self._invoke(
                "get_property_definition", {"property_code": property_code}, {}, {}, None, None
            ),
        )

    async def list_vocabularies(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.VocabularyPage:
        return cast(
            m.VocabularyPage,
            await self._invoke(
                "list_vocabularies", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def get_vocabulary(self, vocabulary_code: str) -> m.Vocabulary:
        return cast(
            m.Vocabulary,
            await self._invoke(
                "get_vocabulary", {"vocabulary_code": vocabulary_code}, {}, {}, None, None
            ),
        )

    async def list_vocabulary_terms(
        self, vocabulary_code: str, *, limit: int | None = None, cursor: str | None = None
    ) -> m.VocabularyTermPage:
        return cast(
            m.VocabularyTermPage,
            await self._invoke(
                "list_vocabulary_terms",
                {"vocabulary_code": vocabulary_code},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def list_models(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.ModelPage:
        return cast(
            m.ModelPage,
            await self._invoke(
                "list_models", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def get_model(self, model_id: str) -> m.InstalledModel:
        return cast(
            m.InstalledModel,
            await self._invoke("get_model", {"model_id": model_id}, {}, {}, None, None),
        )

    async def export_model_bundle(self, model_id: str) -> m.ModelBundle:
        return cast(
            m.ModelBundle,
            await self._invoke("export_model_bundle", {"model_id": model_id}, {}, {}, None, None),
        )

    async def preview_model(
        self, body: m.PreviewModelRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "preview_model", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_model_preview(self, preview_id: str) -> m.ModelPreview:
        return cast(
            m.ModelPreview,
            await self._invoke("get_model_preview", {"preview_id": preview_id}, {}, {}, None, None),
        )

    async def apply_model_preview(
        self,
        preview_id: str,
        body: m.ApplyModelPreviewRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "apply_model_preview",
                {"preview_id": preview_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def list_model_applications(
        self, *, limit: int | None = None, cursor: str | None = None, model_id: str | None = None
    ) -> m.ModelApplicationPage:
        return cast(
            m.ModelApplicationPage,
            await self._invoke(
                "list_model_applications",
                {},
                {"limit": limit, "cursor": cursor, "model_id": model_id},
                {},
                None,
                None,
            ),
        )

    async def list_identities(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.IdentityPage:
        return cast(
            m.IdentityPage,
            await self._invoke(
                "list_identities", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def create_identity(
        self, body: m.CreateIdentityRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_identity", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_identity(self, identity_id: str) -> m.Identity:
        return cast(
            m.Identity,
            await self._invoke("get_identity", {"identity_id": identity_id}, {}, {}, None, None),
        )

    async def update_identity(
        self,
        identity_id: str,
        body: m.UpdateIdentityRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_identity",
                {"identity_id": identity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def delete_identity(
        self, identity_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_identity",
                {"identity_id": identity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_groups(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.GroupPage:
        return cast(
            m.GroupPage,
            await self._invoke(
                "list_groups", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def create_group(self, body: m.GroupRequest, *, idempotency_key: str) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_group", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_group(self, group_id: str) -> m.Group:
        return cast(
            m.Group, await self._invoke("get_group", {"group_id": group_id}, {}, {}, None, None)
        )

    async def update_group(
        self, group_id: str, body: m.GroupPatch, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_group",
                {"group_id": group_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def delete_group(
        self, group_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_group",
                {"group_id": group_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_memberships(
        self, group_id: str, *, limit: int | None = None, cursor: str | None = None
    ) -> m.MembershipPage:
        return cast(
            m.MembershipPage,
            await self._invoke(
                "list_memberships",
                {"group_id": group_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def create_membership(
        self, group_id: str, body: m.CreateMembershipRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_membership",
                {"group_id": group_id},
                {},
                {"Idempotency-Key": idempotency_key},
                body,
                None,
            ),
        )

    async def delete_membership(
        self, membership_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_membership",
                {"membership_id": membership_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_roles(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.RolePage:
        return cast(
            m.RolePage,
            await self._invoke(
                "list_roles", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def list_grants(
        self, *, limit: int | None = None, cursor: str | None = None, subject_id: str | None = None
    ) -> m.GrantPage:
        return cast(
            m.GrantPage,
            await self._invoke(
                "list_grants",
                {},
                {"limit": limit, "cursor": cursor, "subject_id": subject_id},
                {},
                None,
                None,
            ),
        )

    async def create_grant(
        self, body: m.CreateGrantRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_grant", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def delete_grant(
        self, grant_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_grant",
                {"grant_id": grant_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def get_compatibility(self) -> m.CompatibilityReport:
        return cast(
            m.CompatibilityReport, await self._invoke("get_compatibility", {}, {}, {}, None, None)
        )

    async def create_compatibility_assessment(
        self, body: m.CompatibilityAssessmentRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_compatibility_assessment",
                {},
                {},
                {"Idempotency-Key": idempotency_key},
                body,
                None,
            ),
        )

    async def create_handover(
        self, body: m.CreateHandoverRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_handover", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_handover(self, handover_id: str) -> m.Handover:
        return cast(
            m.Handover,
            await self._invoke("get_handover", {"handover_id": handover_id}, {}, {}, None, None),
        )

    async def update_handover(
        self,
        handover_id: str,
        body: m.UpdateHandoverRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_handover",
                {"handover_id": handover_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def list_operations(
        self, *, limit: int | None = None, cursor: str | None = None, state: str | None = None
    ) -> m.OperationPage:
        return cast(
            m.OperationPage,
            await self._invoke(
                "list_operations",
                {},
                {"limit": limit, "cursor": cursor, "state": state},
                {},
                None,
                None,
            ),
        )

    async def get_operation(self, operation_id: str) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke("get_operation", {"operation_id": operation_id}, {}, {}, None, None),
        )

    async def cancel_operation(
        self,
        operation_id: str,
        body: m.CancelOperationRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "cancel_operation",
                {"operation_id": operation_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def list_dataset_files(
        self, dataset_id: str, *, limit: int | None = None, cursor: str | None = None
    ) -> m.DatasetFilePage:
        return cast(
            m.DatasetFilePage,
            await self._invoke(
                "list_dataset_files",
                {"dataset_id": dataset_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def download_dataset_file(
        self, dataset_id: str, file_id: str, *, byte_range: ByteRange | None = None
    ) -> AsyncDownloadStream:
        return cast(
            AsyncDownloadStream,
            await self._invoke(
                "download_dataset_file",
                {"dataset_id": dataset_id, "file_id": file_id},
                {},
                {},
                None,
                byte_range,
            ),
        )

    async def list_entity_files(
        self,
        kind: m.EntityKind,
        entity_id: str,
        *,
        limit: int | None = None,
        cursor: str | None = None,
        parent_id: str | None = None,
        state: str | None = None,
    ) -> m.EntityFilePage:
        return cast(
            m.EntityFilePage,
            await self._invoke(
                "list_entity_files",
                {"kind": kind, "entity_id": entity_id},
                {"limit": limit, "cursor": cursor, "parent_id": parent_id, "state": state},
                {},
                None,
                None,
            ),
        )

    async def create_directory(
        self, body: m.CreateDirectoryRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_directory", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_entity_file(self, file_id: str) -> m.EntityFile:
        return cast(
            m.EntityFile,
            await self._invoke("get_entity_file", {"file_id": file_id}, {}, {}, None, None),
        )

    async def update_entity_file(
        self, file_id: str, body: m.UpdateEntityFileRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def trash_entity_file(
        self, file_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "trash_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def download_entity_file(
        self, file_id: str, *, byte_range: ByteRange | None = None, version: str | None = None
    ) -> AsyncDownloadStream:
        return cast(
            AsyncDownloadStream,
            await self._invoke(
                "download_entity_file",
                {"file_id": file_id},
                {"version": version},
                {},
                None,
                byte_range,
            ),
        )

    async def move_entity_file(
        self, file_id: str, body: m.MoveCopyFileRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "move_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def copy_entity_file(
        self, file_id: str, body: m.MoveCopyFileRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "copy_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def restore_entity_file(
        self, file_id: str, body: m.RestoreFileRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "restore_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def purge_entity_file(
        self, file_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "purge_entity_file",
                {"file_id": file_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_snapshots(
        self,
        kind: m.EntityKind,
        entity_id: str,
        *,
        limit: int | None = None,
        cursor: str | None = None,
    ) -> m.SnapshotPage:
        return cast(
            m.SnapshotPage,
            await self._invoke(
                "list_snapshots",
                {"kind": kind, "entity_id": entity_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def create_snapshot(
        self,
        kind: m.EntityKind,
        entity_id: str,
        body: m.CreateSnapshotRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_snapshot",
                {"kind": kind, "entity_id": entity_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def get_snapshot(self, snapshot_id: str) -> m.Snapshot:
        return cast(
            m.Snapshot,
            await self._invoke("get_snapshot", {"snapshot_id": snapshot_id}, {}, {}, None, None),
        )

    async def delete_snapshot(
        self, snapshot_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "delete_snapshot",
                {"snapshot_id": snapshot_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_snapshot_entries(
        self, snapshot_id: str, *, limit: int | None = None, cursor: str | None = None
    ) -> m.SnapshotEntryPage:
        return cast(
            m.SnapshotEntryPage,
            await self._invoke(
                "list_snapshot_entries",
                {"snapshot_id": snapshot_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def create_transfer(
        self, body: m.CreateTransferRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_transfer", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_transfer(self, transfer_id: str) -> m.Transfer:
        return cast(
            m.Transfer,
            await self._invoke("get_transfer", {"transfer_id": transfer_id}, {}, {}, None, None),
        )

    async def cancel_transfer(
        self, transfer_id: str, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "cancel_transfer",
                {"transfer_id": transfer_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                None,
                None,
            ),
        )

    async def list_transfer_chunks(
        self, transfer_id: str, *, limit: int | None = None, cursor: str | None = None
    ) -> m.TransferChunkPage:
        return cast(
            m.TransferChunkPage,
            await self._invoke(
                "list_transfer_chunks",
                {"transfer_id": transfer_id},
                {"limit": limit, "cursor": cursor},
                {},
                None,
                None,
            ),
        )

    async def put_transfer_chunk(
        self, transfer_id: str, index: str, body: AsyncReader, *, length: int, sha256: str
    ) -> None:
        content = await read_async_upload(body, length, sha256)
        await self._invoke(
            "put_transfer_chunk",
            {"transfer_id": transfer_id, "index": index},
            {},
            chunk_headers(length, sha256),
            content,
            None,
        )

    async def finalize_transfer(
        self,
        transfer_id: str,
        body: m.FinalizeTransferRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "finalize_transfer",
                {"transfer_id": transfer_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def search_entities(self, body: m.SearchRequest) -> m.EntityPage:
        return cast(m.EntityPage, await self._invoke("search_entities", {}, {}, {}, body, None))

    async def list_schema_catalog(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.SchemaCatalogPage:
        return cast(
            m.SchemaCatalogPage,
            await self._invoke(
                "list_schema_catalog", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def get_schema_release(self, schema_release_id: str) -> m.SchemaCatalogRelease:
        return cast(
            m.SchemaCatalogRelease,
            await self._invoke(
                "get_schema_release", {"schema_release_id": schema_release_id}, {}, {}, None, None
            ),
        )

    async def list_processes(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.ProcessPage:
        return cast(
            m.ProcessPage,
            await self._invoke(
                "list_processes", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def create_process(
        self, body: m.ProcessDraftRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_process", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_process(self, process_id: str) -> m.ProcessDefinition:
        return cast(
            m.ProcessDefinition,
            await self._invoke("get_process", {"process_id": process_id}, {}, {}, None, None),
        )

    async def update_process(
        self, process_id: str, body: m.ProcessDraftRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_process",
                {"process_id": process_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def get_process_revision(self, process_id: str, revision: str) -> m.ProcessDefinition:
        return cast(
            m.ProcessDefinition,
            await self._invoke(
                "get_process_revision",
                {"process_id": process_id, "revision": revision},
                {},
                {},
                None,
                None,
            ),
        )

    async def publish_process(
        self, process_id: str, body: m.PublishProcessRequest, *, idempotency_key: str, if_match: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "publish_process",
                {"process_id": process_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def list_schema_proposals(
        self, *, limit: int | None = None, cursor: str | None = None
    ) -> m.SchemaProposalPage:
        return cast(
            m.SchemaProposalPage,
            await self._invoke(
                "list_schema_proposals", {}, {"limit": limit, "cursor": cursor}, {}, None, None
            ),
        )

    async def create_schema_proposal(
        self, body: m.SchemaProposalDraftRequest, *, idempotency_key: str
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "create_schema_proposal", {}, {}, {"Idempotency-Key": idempotency_key}, body, None
            ),
        )

    async def get_schema_proposal(
        self, proposal_id: str, *, revision: str | None = None
    ) -> m.SchemaProposal:
        return cast(
            m.SchemaProposal,
            await self._invoke(
                "get_schema_proposal",
                {"proposal_id": proposal_id},
                {"revision": revision},
                {},
                None,
                None,
            ),
        )

    async def update_schema_proposal(
        self,
        proposal_id: str,
        body: m.SchemaProposalDraftRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "update_schema_proposal",
                {"proposal_id": proposal_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )

    async def export_schema_review_package(self, proposal_id: str) -> m.SchemaReviewPackage:
        return cast(
            m.SchemaReviewPackage,
            await self._invoke(
                "export_schema_review_package", {"proposal_id": proposal_id}, {}, {}, None, None
            ),
        )

    async def check_schema_proposal_review(
        self,
        proposal_id: str,
        body: m.CheckSchemaReviewRequest,
        *,
        idempotency_key: str,
        if_match: str,
    ) -> m.Operation:
        return cast(
            m.Operation,
            await self._invoke(
                "check_schema_proposal_review",
                {"proposal_id": proposal_id},
                {},
                {"Idempotency-Key": idempotency_key, "If-Match": if_match},
                body,
                None,
            ),
        )
