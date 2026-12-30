"""Synchronous public workflow calls. No database or native-service access."""

from __future__ import annotations

import argparse
import sys

from common import request_text, upload_manifest
from openmis import Client
from openmis import models as m
from openmis.helpers import iterate_all, wait_operation
from openmis.transfers import TransferOptions, UploadFile, upload_files


def run(client: Client, args: argparse.Namespace) -> None:
    operation: m.Operation
    command = args.command
    if command == "catalog":
        for entry in iterate_all(
            lambda cursor, limit: client.list_schema_catalog(cursor=cursor, limit=limit)
        ):
            print(entry.to_json())
        return
    if command == "files":
        for entity_file in iterate_all(
            lambda cursor, limit: client.list_entity_files(
                args.kind, args.id, cursor=cursor, limit=limit
            )
        ):
            print(entity_file.to_json())
        return
    if command == "download":
        with args.output.open("xb") as output, client.download_entity_file(args.id) as stream:
            for chunk in stream.iter_bytes():
                output.write(chunk)
        return
    if command == "upload":
        request, file = upload_manifest(args.request, args.source)
        with args.source.open("rb") as source:
            transfer = upload_files(
                client,
                request.target,
                [UploadFile(file.file_key, file.logical_path, int(file.size_bytes), source)],
                create_key=args.key,
                finalize_key=args.finalize_key,
                options=TransferOptions(timeout=args.wait_seconds),
            )
        print(transfer.to_json())
        return
    if command == "review-export":
        print(client.export_schema_review_package(args.id).to_json())
        return
    if command == "handover-status":
        print(client.get_handover(args.id).to_json())
        return
    if command == "wait":
        print(wait_operation(client, args.id, timeout=args.wait_seconds).to_json())
        return
    if command == "preview-model":
        operation = client.preview_model(
            m.PreviewModelRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "apply-model":
        operation = client.apply_model_preview(
            args.id,
            m.ApplyModelPreviewRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "process-create":
        operation = client.create_process(
            m.ProcessDraftRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "process-publish":
        operation = client.publish_process(
            args.id,
            m.PublishProcessRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "review-create":
        operation = client.create_schema_proposal(
            m.SchemaProposalDraftRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
        )
    elif command == "review-check":
        operation = client.check_schema_proposal_review(
            args.id,
            m.CheckSchemaReviewRequest.from_json(request_text(args.request)),
            idempotency_key=args.key,
            if_match=f'"{args.revision}"',
        )
    elif command == "group-create":
        operation = client.create_group(
            m.GroupRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "grant-create":
        operation = client.create_grant(
            m.CreateGrantRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    elif command == "handover-request":
        operation = client.create_handover(
            m.CreateHandoverRequest.from_json(request_text(args.request)), idempotency_key=args.key
        )
    else:
        raise ValueError("Unknown workflow command")
    # Persist this receipt before waiting; a timeout never means cancellation.
    print(f"Accepted operation: {operation.id}", file=sys.stderr, flush=True)
    print(wait_operation(client, operation.id, timeout=args.wait_seconds).to_json())
