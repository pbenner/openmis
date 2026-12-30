//! Per-client configuration; no environment or working-directory discovery.
use std::time::Duration;

#[derive(Clone)]
pub struct ClientOptions {
    pub bearer_token: Option<String>,
    pub allow_loopback_http: bool,
    pub timeout: Duration,
    pub retry_budget: Duration,
    pub max_retries: u8,
    pub retry_delay: Duration,
    pub max_response_bytes: usize,
}

impl Default for ClientOptions {
    fn default() -> Self {
        Self {
            bearer_token: None,
            allow_loopback_http: false,
            timeout: Duration::from_secs(30),
            retry_budget: Duration::from_secs(60),
            max_retries: 2,
            retry_delay: Duration::from_millis(100),
            max_response_bytes: 64 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MutationOptions {
    pub idempotency_key: String,
}

#[derive(Clone, Debug)]
pub struct ConditionalMutationOptions {
    pub idempotency_key: String,
    /// One strong, quoted ETag from the resource response.
    pub if_match: String,
}
