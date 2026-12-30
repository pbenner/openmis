//! Trusted worker bridge for native access administration. HTTP assembly supplies
//! only queued commands; this service alone receives coordinator write handles.
pub(crate) mod commands;
mod worker;
use super::native::{NativeServices, failure};
use crate::auth::{providers::IdentityBinding, settings::AuthConfig};
use openmis_compatibility::openbis_7_0::access_mutations::{AccessKind, AccessRecord};
use openmis_coordination::{coordinator::CoordinatorError, operation::OperationRequest};
use serde_json::Value;
pub use worker::{AccessDispatcher, AccessMutation};

pub const OPERATIONS: [&str; 10] = [
    "create_identity",
    "update_identity",
    "delete_identity",
    "create_group",
    "update_group",
    "delete_group",
    "create_membership",
    "delete_membership",
    "create_grant",
    "delete_grant",
];

#[derive(Clone)]
pub struct AccessMutationServices {
    native: NativeServices,
    bindings: Vec<IdentityBinding>,
}
impl AccessMutationServices {
    /// Bindings come from the same validated, operator-selected configuration as
    /// authentication. Requests cannot install mappings or provision passwords.
    pub fn new(native: NativeServices, authentication: &AuthConfig) -> Self {
        Self {
            native,
            bindings: authentication.bindings.clone(),
        }
    }
    pub fn mutation(&self, request: OperationRequest) -> AccessMutation {
        AccessMutation {
            services: self.clone(),
            request,
            plan: None,
            authorization: None,
        }
    }
    fn value(&self, record: &AccessRecord) -> Value {
        value(record, &self.bindings)
    }
}
pub(crate) fn value(record: &AccessRecord, bindings: &[IdentityBinding]) -> Value {
    let mut value = record.value.clone();
    if record.kind == AccessKind::Identity {
        let mut matching = bindings
            .iter()
            .filter(|b| Some(b.native_user_name.as_str()) == value["user_name"].as_str());
        if let Some(binding) = matching.next()
            && matching.next().is_none()
        {
            value["provider_id"] = Value::String(binding.provider_id.clone());
            value["provider_subject"] = Value::String(binding.subject.clone());
        }
    }
    value
}
