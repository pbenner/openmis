use super::*;

pub(super) async fn files(
    c: &mut PgConnection,
    dataset: i64,
    code: &str,
    files: &[(i64, Option<i64>, PathinfoEntry)],
) -> Result<(), MutationError> {
    // Bound parameter memory and round trips independently of complete payload
    // size. Directory IDs are allocated first, so every parent precedes children.
    for batch in files.chunks(256) {
        let mut ids = Vec::new();
        let mut parents = Vec::new();
        let mut paths = Vec::new();
        let mut names = Vec::new();
        let mut sizes = Vec::new();
        let mut checksums = Vec::new();
        let mut directories = Vec::new();
        let mut times = Vec::new();
        for (id, parent, entry) in batch {
            ids.push(*id);
            parents.push(*parent);
            paths.push(entry.path.as_str());
            names.push(if entry.path.is_empty() {
                code
            } else {
                entry
                    .path
                    .rsplit('/')
                    .next()
                    .ok_or(MutationError::Invalid)?
            });
            sizes.push(entry.size_bytes as i64);
            checksums.push(entry.crc32);
            directories.push(entry.directory);
            times.push(
                chrono::DateTime::from_timestamp_millis(entry.modified_unix_millis)
                    .ok_or(MutationError::Invalid)?
                    .to_rfc3339(),
            );
        }
        sqlx::query("INSERT INTO data_set_files(id,dase_id,parent_id,relative_path,file_name,size_in_bytes,checksum_crc32,checksum,is_directory,last_modified) SELECT f.id,$1,f.parent,f.path,f.name,f.size,f.crc,NULL,f.directory,f.modified::timestamptz FROM unnest($2::bigint[],$3::bigint[],$4::text[],$5::text[],$6::bigint[],$7::integer[],$8::boolean[],$9::text[]) AS f(id,parent,path,name,size,crc,directory,modified)")
            .bind(dataset).bind(ids).bind(parents).bind(paths).bind(names).bind(sizes).bind(checksums).bind(directories).bind(times)
            .execute(&mut *c).await.map_err(database_error)?;
    }
    Ok(())
}
