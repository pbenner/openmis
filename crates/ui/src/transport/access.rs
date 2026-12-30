//! Public access APIs shared by browser and native desktop transports.
use super::*;
use crate::access::{Directory, Entry, Section};
impl Client {
    pub async fn list_identities(
        &self,
        cursor: Option<&str>,
    ) -> Result<dto::IdentityPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["identities"], &query).await
    }
    pub async fn list_groups(&self, cursor: Option<&str>) -> Result<dto::GroupPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["groups"], &query).await
    }
    pub async fn list_roles(&self, cursor: Option<&str>) -> Result<dto::RolePage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["roles"], &query).await
    }
    pub async fn list_grants(
        &self,
        cursor: Option<&str>,
        subject_id: Option<&str>,
    ) -> Result<dto::GrantPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        if let Some(value) = subject_id {
            query.push(("subject_id", value));
        }
        self.get(&["grants"], &query).await
    }
    pub async fn get_identity(&self, id: &str) -> Result<dto::Identity, UiError> {
        self.get(&["identities", id], &[]).await
    }
    pub async fn create_identity(
        &self,
        key: &str,
        input: &dto::CreateIdentityRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["identities"], key, None, input)
            .await
    }
    pub async fn update_identity(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::UpdateIdentityRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("PATCH", &["identities", id], key, Some(revision), input)
            .await
    }
    pub async fn get_group(&self, id: &str) -> Result<dto::Group, UiError> {
        self.get(&["groups", id], &[]).await
    }
    pub async fn create_group(
        &self,
        key: &str,
        input: &dto::GroupRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["groups"], key, None, input)
            .await
    }
    pub async fn update_group(
        &self,
        id: &str,
        key: &str,
        revision: &str,
        input: &dto::GroupPatch,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("PATCH", &["groups", id], key, Some(revision), input)
            .await
    }
    pub async fn delete_identity(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["identities", id], key, Some(revision), None)
            .await
    }
    pub async fn delete_group(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["groups", id], key, Some(revision), None)
            .await
    }
    pub async fn delete_membership(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["memberships", id], key, Some(revision), None)
            .await
    }
    pub async fn delete_grant(
        &self,
        id: &str,
        key: &str,
        revision: &str,
    ) -> Result<dto::Operation, UiError> {
        self.management_body("DELETE", &["grants", id], key, Some(revision), None)
            .await
    }
    pub async fn list_memberships(
        &self,
        group: &str,
        cursor: Option<&str>,
    ) -> Result<dto::MembershipPage, UiError> {
        let mut query = vec![("limit", "25")];
        if let Some(cursor) = cursor {
            query.push(("cursor", cursor));
        }
        self.get(&["groups", group, "memberships"], &query).await
    }
    pub async fn create_membership(
        &self,
        group: &str,
        key: &str,
        input: &dto::CreateMembershipRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["groups", group, "memberships"], key, None, input)
            .await
    }
    pub async fn create_grant(
        &self,
        key: &str,
        input: &dto::CreateGrantRequest,
    ) -> Result<dto::Operation, UiError> {
        self.management_request("POST", &["grants"], key, None, input)
            .await
    }
    pub async fn access_directory(
        &self,
        section: Section,
        group: &str,
        cursor: Option<&str>,
    ) -> Result<Directory, UiError> {
        match section {
            Section::Identities => {
                let result = self.list_identities(cursor).await?;
                Ok(Directory {
                    items: result.items.into_iter().map(Entry::Identity).collect(),
                    page: result.page,
                })
            }
            Section::Groups => {
                let result = self.list_groups(cursor).await?;
                Ok(Directory {
                    items: result.items.into_iter().map(Entry::Group).collect(),
                    page: result.page,
                })
            }
            Section::Memberships => {
                let result = self.list_memberships(group, cursor).await?;
                Ok(Directory {
                    items: result.items.into_iter().map(Entry::Membership).collect(),
                    page: result.page,
                })
            }
            Section::Roles => {
                let result = self.list_roles(cursor).await?;
                Ok(Directory {
                    items: result.items.into_iter().map(Entry::Role).collect(),
                    page: result.page,
                })
            }
            Section::Grants => {
                let result = self.list_grants(cursor, None).await?;
                Ok(Directory {
                    items: result.items.into_iter().map(Entry::Grant).collect(),
                    page: result.page,
                })
            }
        }
    }
}
