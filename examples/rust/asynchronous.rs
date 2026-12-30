//! Async calls share the caller-owned Tokio runtime.
use super::{Command, Result, conditional, emit, key, read, upload_manifest};
use openmis_client::{
    Client, Wire, dto,
    helpers::{Pager, PaginationOptions, WaitOptions},
    transfers::TransferOptions,
    transfers::UploadFile,
};
use tokio::io::AsyncWriteExt;

pub(super) async fn run(client: &Client, command: &Command, wait: &WaitOptions) -> Result<()> {
    let operation = match command {
        Command::Catalog => {
            let mut pager = Pager::new(PaginationOptions::default(), |cursor, limit| async move {
                client
                    .list_schema_catalog(&openmis_client::ListSchemaCatalogOptions {
                        cursor,
                        limit: Some(limit),
                    })
                    .await
            })?;
            while let Some(entry) = pager.next().await? {
                emit(entry)?;
            }
            return Ok(());
        }
        Command::Files { kind, id } => {
            let kind = dto::EntityKind::from_json(&serde_json::to_string(kind)?)?;
            let mut pager = Pager::new(PaginationOptions::default(), |cursor, limit| {
                let kind = kind.clone();
                async move {
                    client
                        .list_entity_files(
                            kind,
                            id,
                            &openmis_client::ListEntityFilesOptions {
                                cursor,
                                limit: Some(limit),
                                ..Default::default()
                            },
                        )
                        .await
                }
            })?;
            while let Some(entry) = pager.next().await? {
                emit(entry)?;
            }
            return Ok(());
        }
        Command::Download { id, output } => {
            let mut destination = tokio::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(output)
                .await?;
            let mut stream = client
                .download_entity_file(id, &Default::default(), None)
                .await?;
            while let Some(chunk) = stream.next_chunk().await? {
                destination.write_all(&chunk).await?;
            }
            return Ok(());
        }
        Command::Upload {
            request,
            source,
            key: creation,
            finalize_key,
        } => {
            let (target, file) = upload_manifest(request, source)?;
            let source = tokio::fs::File::open(source).await?;
            return emit(
                client
                    .upload_files(
                        target,
                        vec![UploadFile {
                            file_key: file.file_key,
                            logical_path: file.logical_path,
                            size: file.size_bytes.0.parse()?,
                            reader: Box::pin(source),
                        }],
                        &key(creation),
                        &key(finalize_key),
                        &TransferOptions {
                            wait: wait.clone(),
                            ..Default::default()
                        },
                    )
                    .await?,
            );
        }
        Command::ReviewExport { id } => {
            return emit(client.export_schema_review_package(id).await?);
        }
        Command::HandoverStatus { id } => return emit(client.get_handover(id).await?),
        Command::Wait { id } => return emit(client.wait_operation(id, wait).await?),
        Command::PreviewModel {
            request,
            key: mutation,
        } => {
            client
                .preview_model(&read(request)?, &key(mutation))
                .await?
        }
        Command::ApplyModel {
            id,
            request,
            revision,
            key: mutation,
        } => {
            client
                .apply_model_preview(id, &read(request)?, &conditional(mutation, revision))
                .await?
        }
        Command::ProcessCreate {
            request,
            key: mutation,
        } => {
            client
                .create_process(&read(request)?, &key(mutation))
                .await?
        }
        Command::ProcessPublish {
            id,
            request,
            revision,
            key: mutation,
        } => {
            client
                .publish_process(id, &read(request)?, &conditional(mutation, revision))
                .await?
        }
        Command::ReviewCreate {
            request,
            key: mutation,
        } => {
            client
                .create_schema_proposal(&read(request)?, &key(mutation))
                .await?
        }
        Command::ReviewCheck {
            id,
            request,
            revision,
            key: mutation,
        } => {
            client
                .check_schema_proposal_review(id, &read(request)?, &conditional(mutation, revision))
                .await?
        }
        Command::GroupCreate {
            request,
            key: mutation,
        } => client.create_group(&read(request)?, &key(mutation)).await?,
        Command::GrantCreate {
            request,
            key: mutation,
        } => client.create_grant(&read(request)?, &key(mutation)).await?,
        Command::HandoverRequest {
            request,
            key: mutation,
        } => {
            client
                .create_handover(&read(request)?, &key(mutation))
                .await?
        }
    };
    // Retain this receipt before waiting; a timeout never means cancellation.
    eprintln!("Accepted operation: {}", operation.id.0);
    emit(client.wait_operation(&operation.id.0, wait).await?)
}
