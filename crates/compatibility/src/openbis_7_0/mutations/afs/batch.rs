//! One locked owner set for a cross-owner operation. Shared collections change
//! only through the planned registrations; their final stamps are captured after
//! the entire set has applied, without weakening any before-state check.
use super::*;

pub struct PlannedAfsOwners {
    plans: Vec<PlannedAfsOwner>,
    sequence: Option<SequencePreview>,
    keys: Vec<Option<i64>>,
}
impl AfsOwnerWriter {
    pub async fn prepare_batch_in(
        &self,
        c: &mut PgConnection,
        actor: &str,
        mut owners: Vec<(Owner, AfsAccess)>,
    ) -> Result<PlannedAfsOwners, MutationError> {
        if owners.is_empty() || owners.len() > 16 {
            return Err(MutationError::Invalid);
        }
        // Native AFS dataset codes are the owner permIds, globally unique across
        // supported owner kinds. Reject aliases before acquiring record locks.
        owners.sort_by(|(a, _), (b, _)| a.id.cmp(&b.id));
        if owners.windows(2).any(|p| p[0].0.id == p[1].0.id) {
            return Err(MutationError::Invalid);
        }
        let mut plans = Vec::new();
        for (owner, mode) in owners {
            plans.push(self.prepare_in(c, actor, owner, mode).await?);
        }
        let count = plans.iter().filter(|p| p.creates_dataset()).count();
        let sequence = if count == 0 {
            None
        } else {
            Some(preview_sequence_in(c, NativeSequence::Dataset, count as u32).await?)
        };
        let mut values = sequence
            .as_ref()
            .map(|s| s.values())
            .unwrap_or_default()
            .iter();
        let mut keys = Vec::new();
        for plan in &mut plans {
            plan.sequence = None;
            let key = if plan.creates_dataset() {
                let key = *values.next().ok_or(MutationError::Changed)?;
                plan.allocated = vec![format!("{}:{key}", NativeSequence::Dataset.name())];
                Some(key)
            } else {
                None
            };
            keys.push(key);
        }
        Ok(PlannedAfsOwners {
            plans,
            sequence,
            keys,
        })
    }
}
impl PlannedAfsOwners {
    pub fn owners(&self) -> &[PlannedAfsOwner] {
        &self.plans
    }
    pub async fn apply_in(&mut self, c: &mut PgConnection) -> Result<(), MutationError> {
        for plan in &self.plans {
            plan.check_before(c).await?;
        }
        if let Some(sequence) = self.sequence.take() {
            sequence.consume_in(c).await?;
        }
        for (plan, key) in self.plans.iter().zip(&self.keys) {
            if let Some(registration) = &plan.registration {
                registration
                    .apply(
                        c,
                        key.ok_or(MutationError::Changed)?,
                        &plan.owner.id,
                        plan.actor_key,
                        &plan.heads,
                    )
                    .await?;
            }
        }
        for plan in &mut self.plans {
            plan.capture_after(c).await?;
        }
        Ok(())
    }
    pub async fn recheck_in(
        &self,
        c: &mut PgConnection,
        access: &AccessDirectory,
    ) -> Result<(), MutationError> {
        for plan in &self.plans {
            plan.recheck_in(c, access).await?;
        }
        Ok(())
    }
}
