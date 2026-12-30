use super::*;
use openmis_domain::transfer::Event;
use std::collections::BTreeMap;
pub struct ChunkReceipt<'a> {
    pub actor: &'a str,
    pub id: &'a str,
    pub revision: &'a str,
    pub index: u64,
    pub sha256: &'a str,
    pub staging_token: &'a str,
    pub now: i64,
    pub epoch: i64,
}
fn active(t: &Transfer, revision: &str, now: i64) -> Result<(), Error> {
    if t.manifest_revision != revision {
        return Err(Error::Precondition);
    }
    if now < t.created_at {
        return Err(Error::Invalid);
    }
    if now >= t.expires_at {
        return Err(Error::Expired);
    }
    Ok(())
}
pub(super) async fn transition(
    c: &mut PgConnection,
    t: &Transfer,
    event: Event,
) -> Result<(), Error> {
    let next = t.state.apply(event).map_err(|_| Error::Precondition)?;
    let state = serde_json::to_value(next).map_err(|_| Error::Invalid)?;
    sqlx::query("UPDATE openmis_control.transfer SET state=$2,version=version+1 WHERE id=$1")
        .bind(&t.id)
        .bind(state.as_str().ok_or(Error::Invalid)?)
        .execute(c)
        .await
        .map_err(fail)?;
    Ok(())
}
impl ControlStore {
    /// Call only after fsync and checksum/length verification by the byte service.
    /// Identical concurrent retries return the original durable receipt.
    pub async fn record_transfer_chunk(
        &self,
        receipt: ChunkReceipt<'_>,
    ) -> Result<AcceptedChunk, Error> {
        let ChunkReceipt {
            actor,
            id,
            revision,
            index,
            sha256,
            staging_token,
            now,
            epoch,
        } = receipt;
        digest(sha256)?;
        identifier(staging_token)?;
        if !staging_token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        {
            return Err(Error::Invalid);
        }
        let mut tx = self.pool.begin().await.map_err(fail)?;
        generation(&mut tx, epoch).await?;
        let t = reads::locked(&mut tx, actor, id).await?;
        active(&t, revision, now)?;
        let chunk = t.manifest.chunk(index).map_err(|_| Error::Invalid)?;
        let old = sqlx::query("SELECT sha256,staging_token,received_at FROM openmis_control.transfer_chunk WHERE transfer_id=$1 AND chunk_index=$2").bind(id).bind(index as i64).fetch_optional(&mut *tx).await.map_err(fail)?;
        if let Some(old) = old {
            if old.get::<String, _>("sha256") != sha256 {
                return Err(Error::Conflict);
            }
            return Ok(AcceptedChunk {
                chunk,
                sha256: sha256.into(),
                staging_token: old.get("staging_token"),
                received_at: old.get("received_at"),
            });
        }
        t.state
            .apply(Event::ChunkAccepted)
            .map_err(|_| Error::Precondition)?;
        sqlx::query("INSERT INTO openmis_control.transfer_chunk(transfer_id,chunk_index,sha256,staging_token,received_at) VALUES($1,$2,$3,$4,$5)")
            .bind(id).bind(index as i64).bind(sha256).bind(staging_token).bind(now).execute(&mut *tx).await.map_err(fail)?;
        sqlx::query("UPDATE openmis_control.transfer SET state='uploading',received_chunks=received_chunks+1,version=version+1 WHERE id=$1").bind(id).execute(&mut *tx).await.map_err(fail)?;
        tx.commit().await.map_err(fail)?;
        Ok(AcceptedChunk {
            chunk,
            sha256: sha256.into(),
            staging_token: staging_token.into(),
            received_at: now,
        })
    }
    /// Whole-file verification is performed by the bounded byte service before
    /// this call. The exact complete checksum set is immutable once sealed.
    pub async fn seal_transfer(
        &self,
        actor: &str,
        id: &str,
        revision: &str,
        checksums: &BTreeMap<String, String>,
        now: i64,
        epoch: i64,
    ) -> Result<Transfer, Error> {
        for checksum in checksums.values() {
            digest(checksum)?;
        }
        let mut tx = self.pool.begin().await.map_err(fail)?;
        generation(&mut tx, epoch).await?;
        let t = reads::locked(&mut tx, actor, id).await?;
        active(&t, revision, now)?;
        if checksums.len() != t.manifest.files().len()
            || t.manifest
                .files()
                .iter()
                .any(|f| !checksums.contains_key(&f.file_key))
            || t.received_chunks != t.manifest.chunk_count()
        {
            return Err(Error::Precondition);
        }
        let document = serde_json::to_value(checksums).map_err(|_| Error::Invalid)?;
        let old: Option<Value> = sqlx::query_scalar(
            "SELECT checksums FROM openmis_control.transfer_verification WHERE transfer_id=$1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(fail)?;
        if let Some(old) = old {
            return if old == document
                && matches!(
                    t.state,
                    State::Staged | State::Publishing | State::Committed
                ) {
                Ok(t)
            } else {
                Err(Error::Conflict)
            };
        }
        transition(&mut tx, &t, Event::Verified).await?;
        sqlx::query("INSERT INTO openmis_control.transfer_verification(transfer_id,checksums,verified_at) VALUES($1,$2,$3)").bind(id).bind(document).bind(now).execute(&mut *tx).await.map_err(fail)?;
        let result = reads::locked(&mut tx, actor, id).await?;
        tx.commit().await.map_err(fail)?;
        Ok(result)
    }
    /// No filesystem cleanup here. Publishing sessions must first resolve their
    /// operation; this method deliberately cannot cancel or expire them.
    pub async fn stop_transfer(
        &self,
        actor: &str,
        id: &str,
        expire: bool,
        now: i64,
        epoch: i64,
    ) -> Result<Transfer, Error> {
        let mut tx = self.pool.begin().await.map_err(fail)?;
        generation(&mut tx, epoch).await?;
        let t = reads::locked(&mut tx, actor, id).await?;
        if now < t.created_at || (expire && now < t.expires_at) {
            return Err(Error::Precondition);
        }
        let goal = if expire {
            State::Expired
        } else {
            State::Cancelled
        };
        if t.state == goal {
            return Ok(t);
        }
        transition(
            &mut tx,
            &t,
            if expire { Event::Expire } else { Event::Cancel },
        )
        .await?;
        let result = reads::locked(&mut tx, actor, id).await?;
        tx.commit().await.map_err(fail)?;
        Ok(result)
    }
}
