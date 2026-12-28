//! Native deletion requests retain the supplied reason, including an empty one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionReason(String);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReasonError {
    Missing,
    Invalid,
}
impl std::fmt::Display for ReasonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Deletion reason: {self:?}")
    }
}
impl std::error::Error for ReasonError {}
impl DeletionReason {
    pub fn parse(value: Option<String>) -> Result<Self, ReasonError> {
        let value = value.ok_or(ReasonError::Missing)?;
        // The pinned native column is varchar(2000), measured in characters.
        // Native API rejects null, but permits empty/whitespace reasons.
        if value.contains('\0') || value.chars().take(2001).count() > 2000 {
            return Err(ReasonError::Invalid);
        }
        Ok(Self(value))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
