//! Registration of a complete, verified physical tree in native pathinfo 010.
//! Bytes, the main catalog and the creation message share the caller's decision.
mod validation;
mod write;
use super::{AuxiliaryIdentity, AuxiliaryKind};
use crate::openbis_7_0::mutations::{
    MutationError, database_error,
    identifiers::{NativeSequence, SequencePreview, preview_sequence_in},
    transaction::TransactionSeal,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathinfoEntry {
    /// Relative to the dataset root; the root itself uses an empty path.
    pub path: String,
    pub directory: bool,
    pub size_bytes: u64,
    pub modified_unix_millis: i64,
    pub crc32: Option<i32>,
}
pub struct PathinfoRegistration {
    identity: AuxiliaryIdentity,
    code: String,
    location: String,
    dataset_id: i64,
    files: Vec<(i64, Option<i64>, PathinfoEntry)>,
    sequences: Option<Vec<SequencePreview>>,
    allocated: Vec<String>,
    seal: TransactionSeal,
    applied: bool,
}
impl PathinfoRegistration {
    pub async fn prepare_in(
        c: &mut PgConnection,
        identity: AuxiliaryIdentity,
        code: &str,
        location: &str,
        entries: Vec<PathinfoEntry>,
    ) -> Result<Self, MutationError> {
        let entries = validation::entries(code, location, entries)?;
        if identity.kind != AuxiliaryKind::PathInfo {
            return Err(MutationError::Invalid);
        }
        identity
            .verify_in(c)
            .await
            .map_err(|_| MutationError::Unsupported)?;
        let existing: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM data_sets WHERE code=$1)")
                .bind(code)
                .fetch_one(&mut *c)
                .await
                .map_err(database_error)?;
        if existing {
            return Err(MutationError::Changed);
        }
        // All allocations are previewed under the same ordered advisory locks;
        // planning does not call nextval or alter native catalogs.
        let dataset = preview_sequence_in(c, NativeSequence::PathinfoDataset, 1).await?;
        let file_ids =
            preview_sequence_in(c, NativeSequence::PathinfoFile, entries.len() as u32).await?;
        let dataset_id = dataset.values()[0];
        let ids: BTreeMap<_, _> = entries
            .iter()
            .zip(file_ids.values())
            .map(|(entry, id)| (entry.path.clone(), *id))
            .collect();
        let files = entries
            .into_iter()
            .zip(file_ids.values())
            .map(|(entry, id)| {
                let parent = if entry.path.is_empty() {
                    None
                } else {
                    Some(ids[entry.path.rsplit_once('/').map_or("", |(p, _)| p)])
                };
                (*id, parent, entry)
            })
            .collect();
        let mut allocated = vec![format!("native-pathinfo-dataset:{dataset_id}")];
        allocated.extend(
            file_ids
                .values()
                .iter()
                .map(|id| format!("native-pathinfo-file:{id}")),
        );
        Ok(Self {
            identity,
            code: code.into(),
            location: location.into(),
            dataset_id,
            files,
            sequences: Some(vec![dataset, file_ids]),
            allocated,
            seal: TransactionSeal::capture(c).await?,
            applied: false,
        })
    }
    pub fn allocated_ids(&self) -> &[String] {
        &self.allocated
    }
    pub fn dataset_id(&self) -> i64 {
        self.dataset_id
    }
    pub fn files(&self) -> &[(i64, Option<i64>, PathinfoEntry)] {
        &self.files
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if self.applied {
            return Err(MutationError::Changed);
        }
        self.identity
            .verify_in(c)
            .await
            .map_err(|_| MutationError::Unsupported)?;
        for sequence in self.sequences.take().ok_or(MutationError::Changed)? {
            sequence.consume_in(c).await?;
        }
        sqlx::query("INSERT INTO data_sets(id,code,location) VALUES($1,$2,$3)")
            .bind(self.dataset_id)
            .bind(&self.code)
            .bind(&self.location)
            .execute(&mut *c)
            .await
            .map_err(database_error)?;
        write::files(c, self.dataset_id, &self.code, &self.files).await?;
        self.applied = true;
        Ok(())
    }
    pub async fn recheck_in(&self, c: &mut PgConnection) -> Result<(), MutationError> {
        self.seal.check(c).await?;
        if !self.applied
            || !Self::verify_in(
                c,
                &self.identity,
                self.dataset_id,
                &self.code,
                &self.location,
                &self.files,
                true,
            )
            .await?
        {
            return Err(MutationError::Changed);
        }
        Ok(())
    }
    /// Recovery verification reads exact durable allocations; it never creates
    /// another index or treats a partial registration as a completed result.
    pub async fn verify_in(
        c: &mut PgConnection,
        identity: &AuxiliaryIdentity,
        dataset_id: i64,
        code: &str,
        location: &str,
        files: &[(i64, Option<i64>, PathinfoEntry)],
        committed: bool,
    ) -> Result<bool, MutationError> {
        if identity.kind != AuxiliaryKind::PathInfo || files.len() > 16_384 {
            return Err(MutationError::Invalid);
        }
        identity
            .verify_in(c)
            .await
            .map_err(|_| MutationError::Unsupported)?;
        let row: Option<(String, String)> =
            sqlx::query_as("SELECT code,location FROM data_sets WHERE id=$1")
                .bind(dataset_id)
                .fetch_optional(&mut *c)
                .await
                .map_err(database_error)?;
        let rows = sqlx::query("SELECT id,parent_id,relative_path,file_name,size_in_bytes,checksum_crc32,checksum IS NULL AS checksum_absent,is_directory,(extract(epoch FROM last_modified)*1000)::bigint AS modified FROM data_set_files WHERE dase_id=$1 ORDER BY id LIMIT $2")
            .bind(dataset_id).bind((files.len()+1) as i64).fetch_all(&mut *c).await.map_err(database_error)?;
        if !committed {
            return Ok(row.is_none() && rows.is_empty());
        }
        if row != Some((code.into(), location.into())) || rows.len() != files.len() {
            return Ok(false);
        }
        for (row, (id, parent, entry)) in rows.into_iter().zip(files) {
            let name = if entry.path.is_empty() {
                code
            } else {
                entry
                    .path
                    .rsplit('/')
                    .next()
                    .ok_or(MutationError::Invalid)?
            };
            if row.get::<i64, _>("id") != *id
                || row.get::<Option<i64>, _>("parent_id") != *parent
                || row.get::<&str, _>("relative_path") != entry.path
                || row.get::<&str, _>("file_name") != name
                || row.get::<i64, _>("size_in_bytes") as u64 != entry.size_bytes
                || row.get::<Option<i32>, _>("checksum_crc32") != entry.crc32
                || !row.get::<bool, _>("checksum_absent")
                || row.get::<bool, _>("is_directory") != entry.directory
                || row.get::<i64, _>("modified") != entry.modified_unix_millis
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
