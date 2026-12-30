use super::Error;

/// Owner-relative logical path. A leading slash denotes the owner root, never
/// the machine root. No decoding, Unicode normalization or cleanup is performed.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct LogicalPath(String);
impl LogicalPath {
    pub fn parse(value: &str) -> Result<Self, Error> {
        // A protocol input bound, not a deployment path or native layout rule.
        if value.len() > 4096
            || !value.starts_with('/')
            || value.contains('\\')
            || value.chars().any(char::is_control)
            || (value != "/" && value[1..].split('/').any(|p| matches!(p, "" | "." | "..")))
        {
            return Err(Error::InvalidPath);
        }
        Ok(Self(value.to_owned()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn is_root(&self) -> bool {
        self.0 == "/"
    }
    pub fn name(&self) -> Option<&str> {
        (!self.is_root()).then(|| self.0.rsplit('/').next().expect("validated path"))
    }
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        let (parent, _) = self.0.rsplit_once('/').expect("validated path");
        Some(Self(if parent.is_empty() { "/" } else { parent }.into()))
    }
    pub fn join(&self, name: &str) -> Result<Self, Error> {
        if name.is_empty() || name.contains('/') {
            return Err(Error::InvalidPath);
        }
        Self::parse(&format!("{}/{}", self.0.trim_end_matches('/'), name))
    }
    pub fn contains(&self, other: &Self) -> bool {
        self == other
            || self.is_root()
            || other
                .0
                .strip_prefix(&self.0)
                .is_some_and(|s| s.starts_with('/'))
    }
}
