//! File presentation semantics. Availability never implies a successful download.
use openmis_contracts::{dto, values::Presence};
pub mod command;

/// Early input feedback; the server remains authoritative for native path rules.
pub fn input_name(value: &str) -> Result<(), &'static str> {
    if value.is_empty()
        || matches!(value, "." | "..")
        || value.contains(['/', '\\'])
        || value.chars().any(char::is_control)
    {
        Err("Enter a name without path separators or control characters.")
    } else {
        Ok(())
    }
}
pub fn snapshot_label(value: &str) -> Result<(), &'static str> {
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        Err("Enter a snapshot label of at most 512 bytes without control characters.")
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub owner: dto::EntityRef,
    pub directories: Vec<(dto::Id, String)>,
}
impl Destination {
    pub fn parent(&self) -> openmis_contracts::values::Nullable<dto::Id> {
        use openmis_contracts::values::Nullable;
        self.directories
            .last()
            .map(|(id, _)| Nullable::Value(id.clone()))
            .unwrap_or(Nullable::Null)
    }
    pub fn label(&self) -> String {
        if self.directories.is_empty() {
            "Top-level files".into()
        } else {
            self.directories
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatasetState {
    Available,
    IndexUnavailable,
    Unavailable,
    Archived,
    External,
    Container,
    Unknown,
}
impl DatasetState {
    pub fn from_storage(storage: &Presence<dto::DatasetStorageView>) -> Self {
        match storage {
            Presence::Missing => Self::Unknown,
            Presence::Present(s) => match s.availability {
                dto::DatasetStorageViewAvailability::Available if s.index_available => {
                    Self::Available
                }
                dto::DatasetStorageViewAvailability::Available => Self::IndexUnavailable,
                dto::DatasetStorageViewAvailability::Unavailable => Self::Unavailable,
                dto::DatasetStorageViewAvailability::Archived => Self::Archived,
                dto::DatasetStorageViewAvailability::External => Self::External,
                dto::DatasetStorageViewAvailability::Container => Self::Container,
            },
        }
    }
    pub fn complete(self) -> bool {
        self == Self::Available
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Available => {
                "Registered file content is available. These registrations are immutable."
            }
            Self::IndexUnavailable => {
                "The file index is unavailable. This is not an empty dataset; refresh or contact your administrator."
            }
            Self::Unavailable => {
                "Dataset storage is unavailable. No successful download can be confirmed."
            }
            Self::Archived => {
                "This dataset is archived. Restore its storage before downloading content."
            }
            Self::External => "These files are held externally and cannot be downloaded here.",
            Self::Container => {
                "This dataset is a container. Open its related datasets to inspect their files."
            }
            Self::Unknown => {
                "Storage availability has not been reported. Refresh before retrieving content."
            }
        }
    }
}
pub fn file_availability(value: &dto::DatasetFileAvailability) -> &'static str {
    match value {
        dto::DatasetFileAvailability::Available => "Available",
        dto::DatasetFileAvailability::Unavailable => "Unavailable",
        dto::DatasetFileAvailability::External => "External content",
        dto::DatasetFileAvailability::Archived => "Archived",
    }
}
