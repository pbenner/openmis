//! Blocking calls run on an ordinary thread and use the SDK-owned runtime.
use super::{Command, Result, conditional, emit, key, read, upload_manifest};
use openmis_client::{
    Wire,
    blocking::{Client, transfers::UploadFile},
    dto,
    helpers::{BlockingPager, PaginationOptions, WaitOptions},
    transfers::TransferOptions,
};

pub(super) fn run(client: &Client, command: &Command, wait: &WaitOptions) -> Result<()> {
    let operation = match command {
        Command::Catalog => {
            let pager = BlockingPager::new(PaginationOptions::default(), |cursor, limit| {
                client.list_schema_catalog(&openmis_client::ListSchemaCatalogOptions {
                    cursor,
                    limit: Some(limit),
                })
            })?;
            for entry in pager {
                emit(entry?)?;
            }
            return Ok(());
        }
        Command::Files { kind, id } => {
            let kind = dto::EntityKind::from_json(&serde_json::to_string(kind)?)?;
            let pager = BlockingPager::new(PaginationOptions::default(), |cursor, limit| {
                client.list_entity_files(
                    kind.clone(),
                    id,
                    &openmis_client::ListEntityFilesOptions {
                        cursor,
                        limit: Some(limit),
                        ..Default::default()
                    },
                )
            })?;
            for entry in pager {
                emit(entry?)?;
            }
            return Ok(());
        }
        Command::Download { id, output } => {
            let mut destination = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(output)?;
            let mut stream = client.download_entity_file(id, &Default::default(), None)?;
            std::io::copy(&mut stream, &mut destination)?;
            return Ok(());
        }
        Command::Upload {
            request,
            source,
            key: creation,
            finalize_key,
        } => {
            let (target, file) = upload_manifest(request, source)?;
            let source = std::fs::File::open(source)?;
            return emit(client.upload_files(
                target,
                vec![UploadFile {
                    file_key: file.file_key,
                    logical_path: file.logical_path,
                    size: file.size_bytes.0.parse()?,
                    reader: Box::new(source),
                }],
                &key(creation),
                &key(finalize_key),
                &TransferOptions {
                    wait: wait.clone(),
                    ..Default::default()
                },
            )?);
        }
        Command::ReviewExport { id } => return emit(client.export_schema_review_package(id)?),
        Command::HandoverStatus { id } => return emit(client.get_handover(id)?),
        Command::Wait { id } => return emit(client.wait_operation(id, wait)?),
        Command::PreviewModel {
            request,
            key: mutation,
        } => client.preview_model(&read(request)?, &key(mutation))?,
        Command::ApplyModel {
            id,
            request,
            revision,
            key: mutation,
        } => client.apply_model_preview(id, &read(request)?, &conditional(mutation, revision))?,
        Command::ProcessCreate {
            request,
            key: mutation,
        } => client.create_process(&read(request)?, &key(mutation))?,
        Command::ProcessPublish {
            id,
            request,
            revision,
            key: mutation,
        } => client.publish_process(id, &read(request)?, &conditional(mutation, revision))?,
        Command::ReviewCreate {
            request,
            key: mutation,
        } => client.create_schema_proposal(&read(request)?, &key(mutation))?,
        Command::ReviewCheck {
            id,
            request,
            revision,
            key: mutation,
        } => client.check_schema_proposal_review(
            id,
            &read(request)?,
            &conditional(mutation, revision),
        )?,
        Command::GroupCreate {
            request,
            key: mutation,
        } => client.create_group(&read(request)?, &key(mutation))?,
        Command::GrantCreate {
            request,
            key: mutation,
        } => client.create_grant(&read(request)?, &key(mutation))?,
        Command::HandoverRequest {
            request,
            key: mutation,
        } => client.create_handover(&read(request)?, &key(mutation))?,
    };
    // Retain this receipt before waiting; a timeout never means cancellation.
    eprintln!("Accepted operation: {}", operation.id.0);
    emit(client.wait_operation(&operation.id.0, wait)?)
}
