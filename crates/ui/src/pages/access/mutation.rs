use crate::{
    access::Entry,
    components::receipt::Mutation,
    transport::{Client, UiError},
};
use openmis_contracts::{dto, values::Presence};
use std::{future::Future, pin::Pin};
#[derive(Clone)]
pub(super) enum Change {
    CreateIdentity(dto::CreateIdentityRequest),
    UpdateIdentity(dto::Identity, dto::UpdateIdentityRequest),
    CreateGroup(dto::GroupRequest),
    UpdateGroup(dto::Group, dto::GroupPatch),
    CreateMembership(String, dto::CreateMembershipRequest),
    CreateGrant(dto::CreateGrantRequest),
    Delete(Entry),
}
impl Mutation for Change {
    type Output = Option<Entry>;
    fn operation(&self) -> &'static str {
        match self {
            Self::CreateIdentity(_) => "create_identity",
            Self::UpdateIdentity(..) => "update_identity",
            Self::CreateGroup(_) => "create_group",
            Self::UpdateGroup(..) => "update_group",
            Self::CreateMembership(..) => "create_membership",
            Self::CreateGrant(_) => "create_grant",
            Self::Delete(Entry::Identity(_)) => "delete_identity",
            Self::Delete(Entry::Group(_)) => "delete_group",
            Self::Delete(Entry::Membership(_)) => "delete_membership",
            Self::Delete(Entry::Grant(_)) => "delete_grant",
            Self::Delete(Entry::Role(_)) => "unsupported",
        }
    }
    fn send(
        &self,
        client: Client,
        key: String,
    ) -> Pin<Box<dyn Future<Output = Result<dto::Operation, UiError>>>> {
        let saved = self.clone();
        Box::pin(async move {
            match saved {
                Self::CreateIdentity(input) => client.create_identity(&key, &input).await,
                Self::UpdateIdentity(old, input) => {
                    client
                        .update_identity(&old.id.0, &key, &old.revision.0, &input)
                        .await
                }
                Self::CreateGroup(input) => client.create_group(&key, &input).await,
                Self::UpdateGroup(old, input) => {
                    client
                        .update_group(&old.id.0, &key, &old.revision.0, &input)
                        .await
                }
                Self::CreateMembership(group, input) => {
                    client.create_membership(&group, &key, &input).await
                }
                Self::CreateGrant(input) => client.create_grant(&key, &input).await,
                Self::Delete(Entry::Identity(old)) => {
                    client
                        .delete_identity(&old.id.0, &key, &old.revision.0)
                        .await
                }
                Self::Delete(Entry::Group(old)) => {
                    client.delete_group(&old.id.0, &key, &old.revision.0).await
                }
                Self::Delete(Entry::Membership(old)) => {
                    client
                        .delete_membership(&old.id.0, &key, &old.revision.0)
                        .await
                }
                Self::Delete(Entry::Grant(old)) => {
                    client.delete_grant(&old.id.0, &key, &old.revision.0).await
                }
                Self::Delete(Entry::Role(_)) => Err(UiError::Protocol),
            }
        })
    }
    fn accepted(&self, operation: &dto::Operation) -> Option<Self::Output> {
        match (self, &operation.result) {
            (
                Self::CreateIdentity(input),
                Presence::Present(dto::OperationResult::Identity { value }),
            ) if value.user_name == input.user_name => {
                Some(Some(Entry::Identity((**value).clone())))
            }
            (
                Self::UpdateIdentity(old, _),
                Presence::Present(dto::OperationResult::Identity { value }),
            ) if value.id == old.id => Some(Some(Entry::Identity((**value).clone()))),
            (
                Self::CreateGroup(input),
                Presence::Present(dto::OperationResult::Group { value }),
            ) if value.code == input.code => Some(Some(Entry::Group((**value).clone()))),
            (
                Self::UpdateGroup(old, _),
                Presence::Present(dto::OperationResult::Group { value }),
            ) if value.id == old.id => Some(Some(Entry::Group((**value).clone()))),
            (
                Self::CreateMembership(group, input),
                Presence::Present(dto::OperationResult::Membership { value }),
            ) if &value.group_id.0 == group && value.identity_id == input.identity_id => {
                Some(Some(Entry::Membership((**value).clone())))
            }
            (
                Self::CreateGrant(input),
                Presence::Present(dto::OperationResult::Grant { value }),
            ) if value.subject == input.subject
                && value.scope == input.scope
                && value.role == input.role =>
            {
                Some(Some(Entry::Grant((**value).clone())))
            }
            (Self::Delete(entry), Presence::Present(dto::OperationResult::Deletion { value })) => {
                entry.matches_deletion(value).then_some(None)
            }
            _ => None,
        }
    }
    fn message(&self, _: &Self::Output) -> String {
        if matches!(self, Self::Delete(_)) {
            "Access entry deleted."
        } else {
            "Access change completed."
        }
        .into()
    }
}
